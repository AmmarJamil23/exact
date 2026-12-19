//! `Info.plist` generation for native macOS `.app` bundles (`LLP 1252` D1/D3).

use crate::MacosAppConfig;
use exact_apple_tool::build::xml_escape;

/// Render a well-formed Apple XML `Info.plist` for `config`.
pub fn render_info_plist(config: &MacosAppConfig) -> Result<String, String> {
    render_info_plist_with_fonts(config, false)
}

/// Render `Info.plist`, optionally advertising bundled `Resources/assets/fonts` via
/// `ATSApplicationFontsPath` (`LLP 1019`, `LLP 1252` Slice 1c).
pub fn render_info_plist_with_fonts(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
) -> Result<String, String> {
    render(config, has_bundled_fonts, "")
}

/// Root menu attributes are literals. Stamp each bundle, including clones of
/// the cached development host, without changing the host executable.
pub(crate) fn render_plan_plist(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
    plan: &exact_plan::Plan,
    packages: &exact_apple_tool::build::native_views::local::Packages,
    digest: Option<&str>,
) -> Result<String, String> {
    use exact_schema::PropId;
    let mut menus = String::new();
    if let Some(digest) = digest {
        menus.push_str(&format!(
            "  <key>ExactPlanSHA256</key><string>{digest}</string>\n"
        ));
    }
    if !packages.callbacks.is_empty() {
        menus.push_str("  <key>ExactAuthenticationSchemes</key><array>\n");
        for scheme in &packages.callbacks {
            menus.push_str(&format!("    <string>{}</string>\n", xml_escape(scheme)));
        }
        menus.push_str("  </array>\n");
    }
    for (name, value) in &packages.purposes {
        menus.push_str(&format!(
            "  <key>{}</key>\n  <string>{}</string>\n",
            xml_escape(name),
            xml_escape(value)
        ));
    }
    for binding in plan.bindings.iter() {
        if binding.kind != exact_plan::BindingKind::Prop {
            continue;
        }
        let key = match PropId::from_wire(binding.id) {
            Some(PropId::MenuKeys) => "ExactMenuKeys",
            Some(PropId::MenuRemove) => "ExactMenuRemove",
            _ => continue,
        };
        let value = exact_apple_tool::selection::literal_string(plan, binding.expr)
            .ok_or_else(|| format!("{key} requires a literal"))?;
        if !value.is_empty() {
            menus.push_str(&format!(
                "  <key>{key}</key>\n  <string>{}</string>\n",
                xml_escape(value)
            ));
        }
    }
    render(config, has_bundled_fonts, &menus)
}

fn render(config: &MacosAppConfig, has_bundled_fonts: bool, menus: &str) -> Result<String, String> {
    config.validate()?;
    let mut metadata = String::new();
    for (key, value) in [
        ("CFBundleDevelopmentRegion", "en"),
        ("CFBundleDisplayName", &config.name),
        ("CFBundleExecutable", &config.executable_name()),
        ("CFBundleIdentifier", &config.bundle_id),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", &config.name),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", &config.version),
        ("CFBundleVersion", &config.build_number),
        ("LSMinimumSystemVersion", &config.minimum_os),
    ] {
        metadata.push_str(&format!(
            "  <key>{key}</key>\n  <string>{}</string>\n",
            xml_escape(value)
        ));
    }
    let start_url = xml_escape(&config.start_url);
    let flag = |key: &str, enabled: bool, pad: &str| {
        if enabled {
            format!("{pad}<key>{key}</key>\n{pad}<true/>\n")
        } else {
            String::new()
        }
    };
    let accessory = flag("LSUIElement", config.accessory, "  ");
    let dock = flag("ExactDockWhenOpen", config.dock_when_open, "  ");
    let otp_key = "NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac";
    let otp = flag(otp_key, config.explicit_otp_autofill, "  ");
    let keep = flag("keepRunning", config.window.keep_running, "    ");
    let compact = flag("compactToolbar", config.window.compact_toolbar, "    ");
    let dimensions = |window: &crate::WindowConfig| {
        let mut xml = String::new();
        for (k, v) in window.dimensions() {
            xml.push_str(&format!("    <key>{k}</key>\n    <real>{v}</real>\n"));
        }
        xml
    };
    let mut sizes = dimensions(&config.window);
    if !config.named_windows.is_empty() {
        sizes.push_str("    <key>named</key>\n    <dict>\n");
        for (name, window) in &config.named_windows {
            let key = xml_escape(name);
            let size = dimensions(window);
            sizes.push_str(&format!(
                "      <key>{key}</key>\n      <dict>\n{size}      </dict>\n"
            ));
        }
        sizes.push_str("    </dict>\n");
    }
    let fonts = if has_bundled_fonts {
        "  <key>ATSApplicationFontsPath</key>\n  <string>assets/fonts</string>\n"
    } else {
        ""
    };
    let workspace = if let Some(workspace) = &config.workspace {
        let json = xml_escape(&serde_json::to_string(workspace).map_err(|e| e.to_string())?);
        format!(
            r#"  <key>ExactWorkspace</key>
  <string>{json}</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>UTF-8 Text</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>NSDocumentClass</key>
      <string>ExactTextDocument</string>
      <key>LSItemContentTypes</key>
      <array><string>public.plain-text</string><string>net.daringfireball.markdown</string></array>
    </dict>
  </array>
"#
        )
    } else {
        String::new()
    };
    let url_types = if config.url_schemes.is_empty() {
        String::new()
    } else {
        let mut schemes = String::new();
        for scheme in &config.url_schemes {
            schemes.push_str(&format!(
                "        <string>{}</string>\n",
                xml_escape(scheme)
            ));
        }
        let id = xml_escape(&config.bundle_id);
        format!("  <key>CFBundleURLTypes</key>\n  <array>\n    <dict>\n      <key>CFBundleURLName</key>\n      <string>{id}</string>\n      <key>CFBundleURLSchemes</key>\n      <array>\n{schemes}      </array>\n    </dict>\n  </array>\n")
    };
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
{metadata}  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
{accessory}{dock}{otp}{fonts}{workspace}{url_types}{menus}  <key>ExactStartURL</key>
  <string>{start_url}</string>
  <key>ExactWindow</key>
  <dict>
{keep}{compact}{sizes}  </dict>
</dict>
</plist>
"#
    ))
}

pub(crate) fn capture_entitlements(
    purposes: &std::collections::BTreeMap<String, String>,
) -> String {
    let mut xml =
        String::from(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>"#);
    for (usage, name) in [
        ("NSCameraUsageDescription", "camera"),
        ("NSMicrophoneUsageDescription", "audio-input"),
    ] {
        if purposes.contains_key(usage) {
            xml.push_str(&format!(
                "<key>com.apple.security.device.{name}</key><true/>"
            ));
        }
    }
    xml.push_str("</dict></plist>");
    xml
}
