//! Bind one immutable UTF-8 input and one packaged TypeScript export.
use exact_plan::{Plan, Value};
use exact_windows::{Answer, Calls, Script, Sources};

pub struct Document {
    text: String,
    script: Script,
}

impl Document {
    pub fn new(plan: &Plan, text: String) -> Result<Self, String> {
        let script = Script::verified(plan, super::MODULE.to_vec(), &[super::INPUT.into()])?;
        Ok(Self { text, script })
    }
}

impl Sources for Document {
    const NAMES: &'static [&'static str] = &[super::INPUT, super::EXPORT];
    const MANIFEST: Option<&'static str> = Some(super::MANIFEST);
}

impl Calls for Document {
    fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        match name {
            super::INPUT if args.is_empty() => answer.give(Ok(Value::str(&self.text))),
            super::EXPORT => self.script.call(name, args, answer),
            _ => answer.give(Err("Unknown document request.".into())),
        }
    }
}
