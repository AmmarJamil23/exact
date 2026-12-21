//! The standard local/storage wire interface on the per-login worker.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use exact_auth_door::Fence;
use exact_js_ibex::{IbexAppCarrier, LocalRequest};
use exact_plan::Value;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub type Partition = (PathBuf, Fence);

pub fn call(
    runtime: &IbexAppCarrier,
    source: &str,
    args: &[u8],
    files: Option<&Partition>,
) -> exact_engine_api::Reply {
    let mut call = runtime.start_local_call(source, args);
    loop {
        if let Some(reply) = call.take_reply() {
            return reply;
        }
        let requests = call.take_requests();
        if requests.is_empty() {
            return super::app::failure("app source has no pending module operation");
        }
        for request in requests {
            if let Err(why) = call.complete(request.id, answer(files, &request)) {
                return super::app::failure(&why);
            }
        }
    }
}

fn answer(files: Option<&Partition>, request: &LocalRequest) -> Result<Vec<u8>, String> {
    let (root, fence) = files.ok_or("account files require a signed-in account")?;
    if request.package != "local/storage" {
        return Err("unsupported account module".into());
    }
    let Ok(Value::List(args)) = Value::from_bytes(&request.args) else {
        return Err("invalid storage arguments".into());
    };
    let [Value::Record(options)] = args.as_slice() else {
        return Err("storage expects one options record".into());
    };
    fence
        .holding(|| operate(root, &request.operation, options))
        .ok_or("account changed during file operation")?
        .map(|value| value.to_bytes())
        .map_err(|e| e.kind().to_string())
}

fn valid(name: &str) -> bool {
    (1..=191).contains(&name.len())
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn operate(root: &Path, op: &str, options: &[Value]) -> io::Result<Value> {
    use io::ErrorKind::{InvalidInput, NotFound};
    // Plan record fields are in lexical order, independent of the declaration.
    let (cache, name) = match (op, options) {
        ("listFiles", [Value::Bool(cache)]) => (*cache, None),
        ("readFile" | "removeFile", [Value::Bool(cache), name])
        | ("writeFile", [Value::Bool(_), Value::Bool(cache), _, name]) => (*cache, Some(name)),
        _ => return Err(InvalidInput.into()),
    };
    let dir = root.join(if cache { "FileCache" } else { "Files" });
    if !root.symlink_metadata()?.is_dir() {
        return Err(InvalidInput.into());
    }
    match fs::create_dir(&dir) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.symlink_metadata()?.is_dir() => {}
        result => result?,
    }
    let lock = fs::File::open(&dir)?;
    lock.lock()?;
    let Some(name) = name else {
        let mut names = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if let Ok(name) = entry.file_name().into_string() {
                if valid(&name) && entry.file_type()?.is_file() {
                    names.push(name);
                }
            }
        }
        names.sort();
        return Ok(Value::list(names.iter().map(|s| Value::str(s)).collect()));
    };
    let name = name
        .as_str()
        .filter(|name| valid(name))
        .ok_or(InvalidInput)?;
    let path = dir.join(name);
    let exists = match path.symlink_metadata() {
        Ok(m) if m.is_file() => true,
        Ok(_) => return Err(InvalidInput.into()),
        Err(e) if e.kind() == NotFound => false,
        Err(e) => return Err(e),
    };
    match op {
        "readFile" => Ok(Value::str(&STANDARD.encode(fs::read(path)?))),
        "removeFile" => {
            if exists {
                fs::remove_file(path)?;
            }
            Ok(Value::Bool(exists))
        }
        "writeFile" => {
            let [Value::Bool(append), _, data, _] = options else {
                return Err(InvalidInput.into());
            };
            let bytes = STANDARD
                .decode(data.as_str().ok_or(InvalidInput)?)
                .map_err(|_| InvalidInput)?;
            let scratch = dir.join(".pending");
            if let Err(e) = fs::remove_file(&scratch) {
                if e.kind() != NotFound {
                    return Err(e);
                }
            }
            let mut file = fs::File::create_new(&scratch)?;
            if exists && *append {
                io::copy(&mut fs::File::open(&path)?, &mut file)?;
            }
            file.write_all(&bytes)?;
            file.sync_all()?;
            fs::rename(scratch, path)?;
            lock.sync_all()?;
            Ok(Value::Bool(true))
        }
        _ => Err(InvalidInput.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_auth_door::{Committed, Unheld};
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };

    struct Login(AtomicU64);
    impl Committed for Login {
        fn holding(&self, revision: u64, _: bool, then: &mut dyn FnMut()) -> Result<(), Unheld> {
            if self.0.load(Ordering::SeqCst) != revision {
                return Err(Unheld::Moved);
            }
            then();
            Ok(())
        }
    }

    #[test]
    fn an_account_source_can_await_a_binary_round_trip() {
        let app = tempfile::tempdir().unwrap();
        let dir = app.path();
        let source = include_str!("../../../apps/notes/release/app.contract")
            .replace("  resource account =", "  resource photoInfo = cachePhoto() as shape Profile else empty(subject=\"\")\n  resource account =")
            .replace("      button \"Sign in\"", "      text photoInfo.subject\n      button \"Sign in\"");
        fs::write(dir.join("app.contract"), source).unwrap();
        let manifest = include_str!("../../../apps/notes/release/app.json").replacen(
            '{',
            r#"{"packages":["local/storage"],"grants":["storage.files"],"#,
            1,
        );
        fs::write(dir.join("app.json"), manifest).unwrap();
        for (file, content) in exact_module_schema::local::install::files("storage").unwrap() {
            let path = dir.join("modules/storage").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        fs::write(
            dir.join("app.ts"),
            r#"
import {writeFile, readFile} from "local/storage";
export async function cachePhoto() {
    const data = new Uint8Array([0, 255, 42]);
    await writeFile({name: "image", cache: false, data, append: false});
    const saved = await readFile({name: "image", cache: false});
    return {subject: String(saved[2])};
}"#,
        )
        .unwrap();
        let contract::PortCompiled::Collection(app) =
            contract::compile_path_ported_for_target(&dir.join("app.contract"), "ios").unwrap()
        else {
            panic!()
        };
        let plan = app.plan.plan();
        let decl = app
            .map
            .publication_declarations(plan, true, false)
            .unwrap()
            .unwrap();
        let script = exact_js_ts_build::calls::compile_app(
            dir,
            &decl.text,
            &["cachePhoto".into()],
            true,
            &Default::default(),
            None,
        )
        .unwrap();
        let carrier = IbexAppCarrier::from_plan(plan.clone(), script, Default::default()).unwrap();
        let fence = Fence::new(
            Arc::new(AtomicU64::new(0)),
            Arc::new(Login(AtomicU64::new(1))),
            1,
        );
        let files = (dir.to_owned(), fence);
        let reply = call(
            &carrier,
            "cachePhoto",
            &Value::list(vec![]).to_bytes(),
            Some(&files),
        );
        assert_eq!(
            reply,
            exact_engine_api::Reply::Called(Ok(Value::record(vec![Value::str("42")]).to_bytes()))
        );
        assert_eq!(fs::read(dir.join("Files/image")).unwrap(), [0, 255, 42]);
    }

    #[test]
    fn a_file_follows_its_account_and_an_old_job_cannot_append() {
        let app = tempfile::tempdir().unwrap();
        let login = Arc::new(Login(AtomicU64::new(1)));
        let open = |account: &str, revision| {
            let dir = app.path().join(account);
            fs::create_dir_all(&dir).unwrap();
            (
                dir,
                Fence::new(Arc::new(AtomicU64::new(0)), login.clone(), revision),
            )
        };
        let first = open("one", 1);
        let run = |partition, op: &str, args| {
            answer(
                partition,
                &LocalRequest {
                    id: 1,
                    package: "local/storage".into(),
                    operation: op.into(),
                    args: Value::list(vec![Value::record(args)]).to_bytes(),
                },
            )
            .map(|bytes| Value::from_bytes(&bytes).unwrap())
        };
        let write = |account, append| {
            run(
                account,
                "writeFile",
                vec![
                    Value::Bool(append),
                    Value::Bool(false),
                    Value::str("AP8="),
                    Value::str("photo"),
                ],
            )
        };
        let read = |account, name: &str, cache| {
            run(
                Some(account),
                "readFile",
                vec![Value::Bool(cache), Value::str(name)],
            )
        };
        assert!(write(None, false).is_err());
        write(Some(&first), false).unwrap();
        write(Some(&first), true).unwrap();
        assert!(read(&first, "photo", true).is_err());
        assert!(read(&first, "../Files/photo", false).is_err());
        login.0.store(2, Ordering::SeqCst);
        assert!(write(Some(&first), true).is_err());
        assert!(read(&first, "photo", false).is_err());
        let second = open("two", 2);
        assert!(read(&second, "photo", false).is_err());
        assert_eq!(
            run(Some(&second), "listFiles", vec![Value::Bool(false)]).unwrap(),
            Value::list(vec![])
        );
        login.0.store(3, Ordering::SeqCst);
        let back = open("one", 3);
        assert_eq!(read(&back, "photo", false).unwrap(), Value::str("AP8A/w=="));
        for exists in [true, false] {
            assert_eq!(
                run(
                    Some(&back),
                    "removeFile",
                    vec![Value::Bool(false), Value::str("photo")]
                )
                .unwrap(),
                Value::Bool(exists)
            );
        }
    }
}
