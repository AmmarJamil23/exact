use super::*;

pub(crate) fn inspect_selected<const DATA: bool, const SELECT: u32>(
    p: &Plan,
    lookup: impl Fn(&str) -> Option<Lower>,
    host: AdmissionHost,
    scan: &mut code::Scan,
    links: Links,
    site: impl FnMut(AdmissionSite, &str),
) -> Result<Admission, String> {
    const WITHOUT_PAGES: u128 =
        exact_plan::table_id::ALL_MASK & !exact_plan::table_id::PAGINATED_MASK;
    if links.admits_pages::<SELECT>() {
        p.validate()
    } else {
        p.validate_admitted::<WITHOUT_PAGES>()
    }
    .map_err(|e| format!("invalid format-7 plan: {e}"))?;
    if p.kernel_schema_digest != catalog::KERNEL_DIGEST {
        return Err("kernel schema digest differs; recompile the plan".into());
    }
    theme::in_batch(&links, p, || {
        inspect_rows::<DATA, SELECT>(p, lookup, host, scan, links, site)
    })
}
