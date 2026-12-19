use super::*;

const NESTED: &str = r#"<div id="t" style="position:relative;display:grid;
    grid-template:80px 90px / 70px 70px 70px;gap:4px">
  <div style="display:grid;grid-template:subgrid / subgrid;grid-column:1 / span 2;
      grid-row:1 / span 2;margin:3px;border:2px solid;padding:5px;gap:12px">
    <div style="display:grid;grid-template:subgrid / subgrid;grid-column:1 / span 2;
        grid-row:1;padding-top:3px">
      <div style="align-self:baseline;height:18px;margin-top:2px" data-offset-y="15"></div>
      <div data-offset-x="78" data-expected-width="56" data-expected-height="63"></div>
    </div>
    <div style="align-self:last baseline;height:24px;margin-bottom:4px" data-offset-y="136"></div>
    <div data-offset-y="88" data-expected-height="76"></div>
  </div>
  <div style="align-self:baseline;height:12px" data-offset-y="21"></div>
  <div style="align-self:last baseline;height:10px" data-offset-y="150"></div>
</div>"#;

#[test]
fn nested_subgrids_share_both_baselines_across_different_gutters() {
    admit(NESTED, CHECK);
    for changed in [
        NESTED.replace("padding-top:3px", "padding-top:0"),
        NESTED.replace("gap:12px", "gap:4px"),
        NESTED.replace("margin-bottom:4px", "margin-bottom:0"),
    ] {
        let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
        assert!(matches!(run.outcome, Outcome::Differs(_)));
    }
}

#[test]
fn subgridded_axes_stretch_even_with_explicit_self_alignment() {
    admit(
        r#"<div id="t" style="display:grid;position:relative;grid-template-columns:120px;
            grid-auto-rows:70px">
          <div style="display:grid;grid-template:subgrid / subgrid;place-self:baseline center;
              border:2px solid;margin:5px;padding:3px">
            <div data-offset-x="10" data-expected-width="100"></div>
          </div>
          <div style="display:grid;grid-template:subgrid / subgrid;place-self:end start;
              border:2px solid;margin:5px;padding:3px">
            <div data-offset-y="80" data-expected-height="50"></div>
          </div>
        </div>"#,
        CHECK,
    );
}

const REVERSED: &str = r#"<div id="t" style="position:relative;display:grid;grid-template:60px / 80px 100px;gap:8px">
  <div style="display:grid;direction:rtl;grid-template:subgrid / subgrid;grid-column:span 2;gap:12px;padding:6px">
    <div style="width:25px" data-offset-x="157"></div>
    <div style="width:18px;justify-self:end" data-offset-x="6"></div>
  </div>
</div>"#;

#[test]
fn reversed_subgrid_counts_tracks_and_aligns_from_its_own_start() {
    admit(REVERSED, CHECK);
    let collapsed = REVERSED
        .replace("width:25px", "margin-inline:60px")
        .replace("157", "122");
    refuse(&collapsed, CHECK, "subgrid direction");
    for value in ["center", "baseline", "last baseline"] {
        refuse(
            &REVERSED.replace("justify-self:end", &format!("justify-self:{value}")),
            CHECK,
            "subgrid direction",
        );
    }
}

#[test]
fn negative_lines_count_from_the_inherited_end_with_a_smaller_gap() {
    admit(
        r#"<div id="t" style="position:relative;display:grid;grid-template:60px / 80px 100px;gap:8px">
          <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;column-gap:4px;padding:6px">
            <div style="grid-row:1;grid-column:1 / -1" data-expected-width="176"></div>
            <div style="grid-row:1;grid-column:-2" data-offset-x="86" data-expected-width="96"></div>
          </div>
        </div>"#,
        CHECK,
    );
}

#[test]
fn shared_tracks_require_static_items_and_resolved_numeric_lines() {
    for (declaration, reason) in [
        ("position:absolute", "subgrid child"),
        ("grid-column:area", "subgrid line name"),
        ("grid-column:3", "subgrid projection"),
        ("grid-row:2", "subgrid projection"),
        ("width:50%", "subgrid item"),
    ] {
        refuse(&REVERSED.replace("width:25px", declaration), CHECK, reason);
    }
    refuse(
        &REVERSED.replace("subgrid / subgrid", "20px / subgrid"),
        CHECK,
        "subgrid axes",
    );
}

#[test]
fn zero_size_spaces_between_inline_grids_keep_their_break_opportunities() {
    let page = r#"<style>
        body { margin:0; font-size:0 }
        .row { display:inline-grid; grid-template:50px / 80px }
        .row > div { display:grid; grid-template:subgrid / subgrid; padding:4px }
        </style>
        <div class="row"><div><div></div></div></div>
        <div id="t" class="row"><div><div data-offset-x="84" data-offset-y="4" data-expected-width="72"></div></div></div>"#;
    admit(page, CHECK);
    let wrapped = page
        .replace("margin:0", "margin:0;width:150px")
        .replace("x=\"84\"", "x=\"4\"")
        .replace("y=\"4\"", "y=\"54\"");
    admit(&wrapped, CHECK);
    refuse(
        &page.replace("font-size:0", "font-size:16px"),
        CHECK,
        "font",
    );
    refuse(
        &page.replace("font-size:0", "font-size:0;white-space:nowrap"),
        CHECK,
        "font",
    );
}

#[test]
fn intrinsic_tracks_need_individual_contributions_at_both_edges() {
    let page = r#"<div id="t" style="display:grid;position:relative;grid-template:70px / auto auto auto;width:360px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;padding:12px;gap:6px">
            <div style="width:32px"></div>
            <div style="width:64px"></div>
        </div>
        <div data-offset-x="282"></div>
    </div>"#;
    admit(page, CHECK);
    let sparse = page.replace(r#"<div style="width:64px"></div>"#, "");
    refuse(&sparse.replace("282", "260"), CHECK, "subgrid contribution");
    let span = sparse.replace("width:32px", "width:32px;grid-column:span 2");
    refuse(&span.replace("282", "259"), CHECK, "subgrid contribution");
}

#[test]
fn inline_grid_exports_its_first_subgridded_item_baseline() {
    let page = r#"<style>
        body {margin:0;font-size:0}
        .row {display:inline-grid;grid-template:60px / 90px}
        .row > div {display:grid;grid-template:subgrid / subgrid;padding:4px}
        </style>
        <div id="t" class="row" data-offset-y="24"><div><div style="height:18px" data-offset-y="28"></div></div></div>
        <div class="row"><div><div style="height:42px"></div></div></div>"#;
    admit(page, CHECK);
    let changed = page.replace("42px", "18px");
    let run = fixture(&changed, CHECK, crate::seeds::HARNESS);
    assert!(matches!(run.outcome, Outcome::Differs(_)));
}

#[test]
fn sparse_subgrids_export_both_baselines_from_the_occupied_cell() {
    for align in ["baseline", "last baseline"] {
        for (cell, first, peer) in [("1 / 2", 25, 0), ("2 / 1", 0, 21)] {
            admit(
                &format!(
                    r#"<style>.grid {{display:grid;grid-template:50px 60px / 55px 65px}}</style>
                    <div id="t" style="display:flex;position:relative;align-items:{align}">
                      <div class="grid" data-offset-y="{first}">
                        <div style="display:grid;grid-template:subgrid/subgrid;grid-area:1/1/-1/-1;padding:4px">
                          <div style="grid-area:{cell};height:13px"></div>
                        </div>
                      </div>
                      <div class="grid" data-offset-y="{peer}"><div style="height:42px"></div></div>
                    </div>"#
                ),
                CHECK,
            );
        }
    }
}

#[test]
fn an_outer_baseline_can_depend_on_the_whole_subgrid_area() {
    let page = r#"<div id="t" style="display:flex;position:relative;align-items:baseline">
        <div style="display:grid;grid-template:50px 60px / 55px 65px">
          <div style="display:grid;grid-template:subgrid/subgrid;grid-area:1/1/-1/-1;margin:3px">
            <div style="grid-row:2;height:10px"></div>
          </div>
          <div style="grid-row:1;grid-column:1;height:23px"></div>
        </div>
        <div data-offset-y="18" style="height:42px"></div>
    </div>"#;
    refuse(page, CHECK, "subgrid baseline");
    let empty = page
        .replace(r#"<div style="grid-row:2;height:10px"></div>"#, "")
        .replace(
            r#"<div style="grid-row:1;grid-column:1;height:23px"></div>"#,
            "",
        )
        .replace(r#"y="18""#, r#"y="65""#);
    refuse(&empty, CHECK, "subgrid baseline");
}

#[test]
fn projected_margins_are_private_to_static_layout() {
    refuse(
        &NESTED.replace(r#"data-offset-x="78""#, r#"data-expected-margin-left="0""#),
        CHECK,
        "subgrid checks",
    );
    refuse(
        NESTED,
        "<script>t.style.width = '420px'; checkLayout('#t');</script>",
        "subgrid checks",
    );
}

#[test]
fn shared_gutters_require_known_spacing_and_in_flow_descendants() {
    refuse(
        &NESTED.replace("gap:4px", "gap:4px;justify-content:space-between"),
        CHECK,
        "subgrid container",
    );
    refuse(
        &NESTED.replace(
            r#"data-offset-y="15"></div>"#,
            r#"data-offset-y="15"><div style="position:fixed;bottom:3px"></div></div>"#,
        ),
        CHECK,
        "subgrid child",
    );
}

#[test]
fn fixed_edge_tracks_must_fit_their_subgrid_edges() {
    let page = r#"<div id="t" style="display:grid;position:relative;grid-template:70px / 1px 1px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;padding:4px;border:3px solid" data-expected-width="2">
            <div style="width:40px" data-offset-x="7"></div>
            <div style="width:75px" data-offset-x="1"></div>
        </div>
    </div>"#;
    let fits = page
        .replace("1px 1px", "8px 8px")
        .replace(r#"width="2""#, r#"width="16""#)
        .replace(r#"x="1""#, r#"x="8""#);
    admit(&fits, CHECK);
    refuse(page, CHECK, "subgrid edges");
    let rows = r#"<div id="t" style="display:grid;position:relative;grid-template:1px 1px / 70px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-row:span 2;padding:4px;border:3px solid" data-expected-height="14">
            <div style="height:40px" data-offset-y="7"></div>
            <div style="height:75px" data-offset-y="1"></div>
        </div>
    </div>"#;
    refuse(rows, CHECK, "subgrid edges");
}

#[test]
fn a_smaller_gap_can_change_the_minimum_of_an_automatic_track() {
    let page = r#"<div id="t" style="display:grid;position:relative;grid-template:70px / auto auto;width:45px;gap:20px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;padding:2px;gap:0" data-expected-width="54">
            <div style="width:40px"></div>
            <div data-offset-x="42" data-expected-width="10"></div>
        </div>
    </div>"#;
    refuse(page, CHECK, "subgrid contribution");
}

#[test]
fn shared_margins_do_not_set_the_minimum_of_a_mixed_span() {
    let page = r#"<div id="t" style="display:grid;position:relative;width:10px;grid-template:120px / auto 1px">
        <div style="display:grid;grid-template:subgrid / subgrid;grid-column:span 2;margin:20px">
            <div data-expected-width="0"></div><div data-offset-x="20"></div>
        </div>
    </div>"#;
    refuse(page, CHECK, "subgrid tracks");
}
