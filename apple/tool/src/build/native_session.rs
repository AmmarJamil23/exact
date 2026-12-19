//! Build-time bindings for a UIKit host that owns a clocked, shown-input session.
//!
//! Use the product builder when Exact owns your app. Use this emitter when you
//! already link `exact_clock_shown_create_styled_inputs_dialogs`. Your bridge
//! supplies that constructor, styled measurement, dialogs, field queue and
//! submit entries. Your app retains its launch, registry, transport and menus.
//!
//! Declare only implementations you compile, with their matching Swift defines.
//! For example, `visual_effects()` assumes `VISUAL_STYLE`. An authored opacity
//! alone keeps the fallback. The emitter selects input receivers from the plan
//! and secure capture from its password fields. Your host admits the plan,
//! observes wall-clock changes if it reads the time, and checks the final link.
//!
//! ```
//! # fn example(plan: &exact_plan::Plan) -> exact_apple_tool::Result<()> {
//! use exact_apple_tool::build::native_session::Host;
//! let bindings = Host::default().field().native_hints().command_drain().emit(plan)?;
//! # Ok(())
//! # }
//! ```

use super::captured_inputs::{self, CapturedInputs, LinkSelection};
use super::swift_hooks::{self, SwiftHooks};
use super::{haptics, sharing};
use crate::{selection, Failure, Result};
use exact_plan::Plan;
use std::path::PathBuf;

/// The session services and UIKit implementations linked by your host.
/// The default keeps Exact's fallbacks for every optional implementation.
#[derive(Default)]
#[must_use]
pub struct Host {
    hooks: SwiftHooks,
    links: LinkSelection,
    command_drain: bool,
}

/// Generated source for the host's build.
#[must_use]
#[non_exhaustive]
pub struct Bindings {
    /// Append these declarations to your bridging header.
    pub header: String,
    /// Compile this file alongside your session view and registry.
    pub swift: String,
    /// Include these C declarations where the gesture bridge sees them.
    /// Empty unless the host links gestures.
    pub gesture_header: &'static str,
    /// Also compile these SDK companions for command delivery and gesture cues.
    pub required_sources: Vec<PathBuf>,
}

macro_rules! capabilities {
    (($record:ident) $($name:ident => $description:literal),+ $(,)?) => {
        $(#[doc = $description]
        pub fn $name(mut self) -> Self {
            self.$record.$name = true;
            self
        })+
    };
}

impl Host {
    /// Acknowledge host commands even when the initial plan has none.
    /// With [native fields](Self::field), also compile `FieldFocus.swift`.
    /// The emitted source list covers `selectText` and `setRangeText`.
    pub fn command_drain(mut self) -> Self {
        self.command_drain = true;
        self
    }
    capabilities! {(links)
        reports => "Report list scrolls and renewals to this session.",
        navigation => "Bind the host's window, owner and navigation entries.",
    }
    capabilities! {(hooks)
        appearance => "Use the scene's styled controls and boxes.",
        heading => "Use native headings.",
        text_styles => "Link the TEXT_STYLES implementation.",
        typography => "Use TypographyLabel for text.",
        button => "Use native buttons.",
        field => "Compile Field.swift and KeyboardHost.swift with FIELD.",
        padded_fields => "Use InsetTextField with [fields](Self::field) and [native hints](Self::native_hints).",
        field_input => "Link FIELD_INPUT to deliver edits from [fields](Self::field).",
        field_keys => "Link FIELD_KEYS for hardware keys, including capture and bubble handlers.",
        textarea => "Use native text areas with the [field](Self::field) presenter.",
        growing_textarea => "Use GrowingTextArea for [text areas](Self::textarea).",
        native_hints => "Link NATIVE_HINTS and the synchronous decision entries for presenters that call nativeInput.",
        images => "Use the host's image views.",
        material => "Use native material effects.",
        box_shadow => "Paint box shadows.",
        transform => "Apply native transforms.",
        hover => "Install the hover receiver with [native hints](Self::native_hints) to deliver its input.",
        visual_effects => "Link VISUAL_STYLE for native appearances.",
        test_identifiers => "Bind test identifiers to this session.",
        scene_content => "Mount the host's scene content.",
        accessibility => "Use native accessibility.",
        row_recycle => "Reuse native list rows.",
        scroll => "Use native scroll views.",
        scroll_touch => "Use scroll touch handling.",
        viewport => "Link VIEWPORT for viewport samples.",
        fold_env => "Use the host's fold environment.",
        clock => "Wake the view for session deadlines.",
        alerts => "Use native alerts.",
        gestures => "Compile GestureBridge.swift with [native hints](Self::native_hints). Custom haptic resources require the product builder.",
        layout_pan => "Compile LayoutPan.swift and NativeInput.swift with [transforms](Self::transform) and [native hints](Self::native_hints).",
        gesture_commits => "Deliver commits through the [gesture bridge](Self::gestures).",
    }

    /// Generate the C and Swift sides of the same session.
    ///
    /// # Errors
    ///
    /// Gesture programs need the bridge and native hints. Layout pans use
    /// transforms and native hints directly. Editors that select or replace
    /// text need native fields and a command drain.
    pub fn emit(mut self, plan: &Plan) -> Result<Bindings> {
        let hooks = &mut self.hooks;
        let bridge = swift_hooks::needs_gesture_bridge(plan);
        let pan = exact_core_plan::presentation::hears_pan(plan);
        if pan && !hooks.layout_pan {
            return Err(Failure::check(
                "Link LayoutPan.swift and declare layout_pan() to handle pan events.",
            ));
        }
        if hooks.layout_pan && !(hooks.transform && hooks.native_hints) {
            return Err(Failure::check(
                "Layout pans require transform() and native_hints().",
            ));
        }
        if !hooks.gestures && (hooks.gesture_commits || bridge) {
            return Err(Failure::check(
                "Link GestureBridge.swift and declare gestures() to receive gestures.",
            ));
        }
        if hooks.gestures && !hooks.native_hints {
            return Err(Failure::check(
                "The gesture bridge requires NATIVE_HINTS. Declare native_hints().",
            ));
        }
        // LayoutPan sends native input directly. A gesture program also needs a Swift dispatcher.
        let gesture_receiver = hooks.gesture_commits || (pan && !bridge);
        if !gesture_receiver && swift_hooks::plan_uses_gesture_commits(plan) {
            return Err(Failure::check(
                "The plan handles gesture commits. Declare gesture_commits() to deliver them.",
            ));
        }
        let files = sharing::select(plan, false, false, false)
            .map_err(|(_, reason)| Failure::check(reason))?
            .editor_sources;
        if !files.is_empty() && !(hooks.field && self.command_drain) {
            return Err(Failure::check(
                "Editor commands require field() and command_drain().",
            ));
        }

        let mut bindings = Bindings {
            header: String::new(),
            swift: String::from("import UIKit\n"),
            required_sources: files.into_iter().map(|p| crate::root().join(p)).collect(),
            gesture_header: if hooks.gestures {
                swift_hooks::GESTURE_BRIDGE_C_HEADER
            } else {
                ""
            },
        };
        let Bindings {
            header,
            swift,
            required_sources: files,
            ..
        } = &mut bindings;
        let carrier = CapturedInputs::CLOCK_SHOWN;
        hooks.captured_shown = carrier.shown;
        hooks.captured_clock = hooks.clock;
        self.links.native = hooks.native_hints;
        carrier.emit(header, swift, self.links);

        let submit = selection::field_submit(plan);
        let keys = selection::window_keys(plan) || selection::separator_keys(plan);
        let receivers = [
            selection::field_policy(plan),
            submit,
            keys,
            hooks.hover,
            gesture_receiver,
        ];
        captured_inputs::emit_installers(header, swift, false, false, receivers);
        if hooks.test_identifiers {
            carrier.emit_identifiers(header, swift, false);
        }
        *swift += &swift_hooks::create_app_session(
            "exact_clock_shown_create_styled_inputs_dialogs",
            "measureStyledText",
            false,
        );
        hooks.emit(swift);
        if hooks.field {
            let secure = selection::secure_field_text(plan).then_some(carrier.prefix());
            captured_inputs::emit_field_capture(header, swift, carrier.shown, secure, submit);
        }

        if self.command_drain {
            sharing::emit_drain(Some(carrier), false, files, header, swift);
        }
        hooks.select_menus(swift, files, false, false, false, hooks.images);
        haptics::Patterns::default().link(None, hooks.gestures, header, swift, files);

        Ok(bindings)
    }
}

#[cfg(test)]
#[path = "native_session_tests.rs"]
mod tests;
