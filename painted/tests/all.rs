// Explicit paths let each suite find the shared sibling module with `mod support;`.
#[path = "acceptance.rs"]
mod acceptance;
#[path = "browser.rs"]
mod browser;
#[path = "changes.rs"]
mod changes;
#[path = "oracle.rs"]
mod oracle;
#[path = "pass2.rs"]
mod pass2;
#[path = "pixels.rs"]
mod pixels;
