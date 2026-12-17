use super::*;

#[test]
fn relative_scroll_wire_keeps_the_node_and_both_fractional_deltas_together() {
    let [x, y] = [23.5, -0.25].map(f32::to_bits);
    let commands = [
        HostCommand::Focus(9),
        HostCommand::Share(Some(Box::new(exact_core_engine::ShareRequest {
            origin: None,
            title: String::new(),
            text: "X".into(),
            url: None,
            pictures: Vec::new(),
        }))),
        HostCommand::ScrollBy(u32::MAX, [x, y]),
        HostCommand::RemoveAllRanges,
        HostCommand::SetPageZoom(1.1_f64.to_bits()),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (2, 9),
        (53, 0),
        (12, b'X' as u32),
        (15, 1),
        (54, u32::MAX),
        (55, x),
        (56, y),
        (61, 0),
        (70, 0x9999_999a),
        (71, 0x3ff1_9999),
        (3, 0),
    ]));
}

#[test]
fn an_opened_url_keeps_each_scalar_between_its_start_and_open_words() {
    let commands = [
        HostCommand::OpenUrl("a:é".into()),
        HostCommand::OpenUrl(String::new()),
        HostCommand::Blur,
    ];
    assert!(commands.into_iter().flat_map(host_command_wire).eq([
        (57, 0),
        (58, u32::from('a')),
        (58, u32::from(':')),
        (58, u32::from('é')),
        (59, 0),
        (57, 0),
        (59, 0),
        (3, 0),
    ]));
}
