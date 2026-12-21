use super::*;

pub(super) fn stage(
    app: &Path,
    plan: &exact_plan::Plan,
    dir: &Path,
    calls: &mut String,
    presentations: &mut String,
) -> Result<String> {
    let auth = crate::account_provider(app)?;
    let config = [
        auth.issuer,
        auth.authorization_endpoint,
        auth.token_endpoint,
        auth.user_info_endpoint.unwrap(),
        auth.client_id,
        auth.callback,
        auth.scopes.join(" "),
    ]
    .iter()
    .map(|s| serde_json::to_string(s).unwrap().replace('$', "\\$"))
    .collect::<Vec<_>>()
    .join(", ");
    write(dir, "Account.kt", include_str!("Account.kt"))?;
    presentations.push_str("        \"exact/account/exactSignIn\" -> emptySet<String>()\n");
    calls.push_str("        \"exact/account\" -> account.reply(context, operation)\n");
    // Serialize only fields requested by each source, in the plan's record order.
    let mut branches = String::new();
    for row in &plan.sources {
        let name = plan.str(row.name);
        if !exact_plan::is_account_source(name) {
            continue;
        }
        let fields = plan.type_(row.ty).fields;
        let mut body = String::new();
        for field in fields.iter() {
            let key = plan.str(plan.field(field).name);
            let method = match (name == "exactAccount", key) {
                (true, "state" | "subject" | "error") | (false, "code" | "message") => "text",
                (false, "ok" | "retryable") => "boolean",
                _ => return Err(format!("unsupported Android {name} field {key}")),
            };
            body.push_str(&format!("                out.{method}(result.{key})\n"));
        }
        branches.push_str(&format!(
            "            \"{name}\" -> out.record({}) {{\n{body}            }}\n",
            fields.len
        ));
    }
    Ok(format!("    private val account = Account({config}) {{ name, result ->\n        val out = Answer()\n        when (name) {{\n{branches}            else -> error(\"Unknown account operation\")\n        }}\n        out.finish()\n    }}\n"))
}
