# Native gamepads

For a native window, register one controller adapter before calling `exact_game_native::run(options)`. For example, set `options.start = options.start.gamepads(connect)` on the result of `exact_game_greybox::window()`. The window keeps its event loop and audio consumer. Supply `connect` as a function taking `exact_game_native::Wake` and returning `Result<Box<dyn std::any::Any>, String>`. It runs once on the world thread. Return a subscription whose drop stops the adapter. Report a setup failure with `Err`.

On Windows, use one XInput source for physical pads and Steam Input gamepad emulation. Forward changes with `wake.pad(index, event)` using `exact_game_session::Pad`. Send the left stick as normalized `Pad::Axis` values with up positive, and `Pad::Button` edges for South and East. The first sample joins player zero. Send `Pad::Left` on disconnect and reset the adapter's previous state for that index. Focus loss releases held controls. Samples arriving without focus cannot press them again. Stop sending when `pad` returns false. Held and scripted runs ignore the adapter.

See [Grey Box bindings and gameplay](../fixtures/greybox/tests/gamepad.rs) and [disconnect and focus tests](../native/tests/devices.rs).
