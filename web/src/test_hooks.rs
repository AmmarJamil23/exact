//! Browser access to a development publication's held root values and app calls.
use crate::{app_data::esm::encode_arg, plan::Plan, resource::quote};
use std::borrow::Cow;

pub(crate) fn source_call<'a>(plan: &Plan, name: &str, args: &str, call: &'a str) -> Cow<'a, str> {
    if plan.facts.test_hooks {
        format!("$testCall({name},{args},()=>{call})").into()
    } else {
        call.into()
    }
}

pub(crate) fn runtime(plan: &Plan, reached: &[u32], root_only: bool) -> Result<String, String> {
    let mut values = Vec::new();
    let mut expose = |name, ty, expr: String| -> Result<(), String> {
        let key = quote(plan.str(name));
        let value = encode_arg(plan, ty, "v", 0)?;
        let getter = if value == "v" {
            expr
        } else {
            format!("(v=>v==null?v:{value})({expr})")
        };
        values.push(format!("[{key}]:()=>{getter}"));
        Ok(())
    };
    for (i, id) in reached.iter().enumerate() {
        let s = &plan.slots[*id as usize];
        if s.owner.is_none() {
            expose(s.name, s.ty, format!("s{i}"))?;
        }
    }
    // A test read must never start a derive or alter its dependency cache.
    let derives = plan.facts.derive_functions.borrow();
    for (id, d) in plan.derives.iter().enumerate() {
        if d.owner.is_none() && !d.unsettled && derives.contains_key(&(id as u32)) {
            let key = if root_only {
                id.to_string()
            } else {
                format!("'{id}|'")
            };
            expose(d.name, d.ty, format!("deriveCache.get({key})?.value"))?;
        }
    }
    for (i, r) in plan.resources.iter().enumerate() {
        expose(r.name, r.ty, format!("resources[{i}]?.value"))?;
    }
    Ok(include_str!("test-hooks.js").replace("/*values*/", &values.join(",")))
}
