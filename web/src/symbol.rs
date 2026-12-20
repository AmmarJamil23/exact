use super::PropId;
use std::collections::BTreeMap;

/// Portable web artwork is declared in the schema under the repository's MIT licence.
/// Opaque platform names with no web row remain a named build refusal.
pub(crate) fn symbol(plan: &exact_plan::Plan, source: &str) -> Result<(String, String), String> {
    let icon = exact_core_plan::icons::resolve_source(plan, source);
    let source = icon.as_deref().unwrap_or(source);
    let name = source
        .strip_prefix("symbol:")
        .ok_or("symbol source needs its namespace")?;
    let art=exact_kernel_style::symbol_path(name).ok_or_else(||format!("imageSource {source} has no licensed portable web glyph; supply application SVG art or a browser image URL"))?;
    let paint = if art.filled {
        format!(
            "fill=\"currentColor\" fill-rule=\"{}\"",
            if art.even_odd { "evenodd" } else { "nonzero" }
        )
    } else {
        "fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"".into()
    };
    Ok((
        art.view_box.into(),
        art.d
            .split(';')
            .map(|d| format!("<path d=\"{}\" {paint}></path>", super::super::escape(d)))
            .collect(),
    ))
}

/// A design with portable icons can construct icon names from live data.
/// Literal sources still go through the static symbol and URL checks.
pub(crate) fn dynamic(plan: &crate::plan::Plan, code: exact_plan::Code) -> bool {
    !plan.icons.is_empty()
        && !matches!(
            crate::lowering::lower(plan, code),
            Ok(crate::lowering::Body {
                value: crate::lowering::Expr::Text(_),
                ..
            })
        )
}

pub(crate) fn wrap(plan: &crate::plan::Plan, node: &exact_plan::NodesRow, row: String) -> String {
    if node.node_type != exact_kernel_style::NodeType::Image as u8
        || !node.bindings.iter().any(|b| {
            let b = plan.binding(b);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == PropId::ImageSource as u16
                && dynamic(plan, b.expr)
        })
    {
        return row;
    }
    let tinted = crate::mode::style(plan, node, exact_kernel_style::StyleId::TintColor).is_some();
    format!("$symbolRow({row},{tinted})")
}

/// Only declared portable art reaches data-symbol. A live string selects an
/// entry or takes the normal guarded browser URL path.
pub(crate) fn runtime(plan: &crate::plan::Plan) -> String {
    let mut sources = BTreeMap::new();
    let keys =
        plan.icons
            .iter()
            .map(|icon| plan.str(icon.name))
            .chain(plan.strings.iter().filter_map(|s| {
                s.strip_prefix("symbol:")
                    .or_else(|| exact_kernel_style::generated::symbol_role(s).map(|_| s))
            }));
    for name in keys {
        let source = format!("symbol:{name}");
        if let Ok(art) = symbol(plan, &source) {
            sources.insert(source, art);
        }
    }
    let urls = serde_json::to_string(&sources).unwrap();
    format!(
        "const $symbols={};{}",
        crate::sanitize::escape_inline_script(&urls),
        include_str!("symbol.js")
    )
}
