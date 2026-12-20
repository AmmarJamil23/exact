//! Bind one immutable UTF-8 input and one packaged TypeScript export.
use exact_plan::{Plan, Value};
use exact_windows::{Answer, Calls, Script, Sources};

pub struct Document<const FIELD: bool, const SAVE: bool = false> {
    text: String,
    script: Script,
}

impl<const FIELD: bool, const SAVE: bool> Document<FIELD, SAVE> {
    pub fn new(plan: &Plan, text: String) -> Result<Self, String> {
        let script = Script::verified(plan, super::MODULE.to_vec(), &[super::INPUT.into()])?;
        Ok(Self { text, script })
    }
}

impl<const FIELD: bool, const SAVE: bool> Sources for Document<FIELD, SAVE> {
    #[cfg(feature = "text-export")]
    const TEXT_EXPORT: bool = SAVE;
    #[cfg(feature = "fields")]
    const SINGLE_INPUT: bool = FIELD;
    const NAMES: &'static [&'static str] = &[super::INPUT, super::EXPORT];
    const MANIFEST: Option<&'static str> = Some(super::MANIFEST);
}

impl<const FIELD: bool, const SAVE: bool> Calls for Document<FIELD, SAVE> {
    fn call(&mut self, name: &str, args: &[Value], answer: Answer) {
        match name {
            super::INPUT if args.is_empty() => answer.give(Ok(Value::str(&self.text))),
            super::EXPORT => self.script.call(name, args, answer),
            _ => answer.give(Err("Unknown document request.".into())),
        }
    }
}
