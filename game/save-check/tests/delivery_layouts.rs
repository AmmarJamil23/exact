use exact_game_core::*;

mod stable {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 0)]
        pub x: u8,
        #[data(tag = 1)]
        pub y: u8,
    }
}
mod configured {
    use super::*;
    #[cfg(debug_assertions)]
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 0)]
        pub x: u8,
        #[data(tag = 1)]
        pub y: u8,
    }
    #[cfg(not(debug_assertions))]
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 1)]
        pub y: u8,
        #[data(tag = 0)]
        pub x: u8,
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Args {
    left: stable::Pair,
    right: configured::Pair,
}
struct Build;
impl Game for Build {
    type Args = Args;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &Args) {}
    fn tick(_: &mut World, _: &Input, _: &Args) {}
}
#[test]
fn a_native_description_checks_the_layouts_of_its_configuration() {
    let description = std::panic::catch_unwind(Sim::describe::<Build>);
    assert_eq!(
        description.is_ok(),
        cfg!(debug_assertions),
        "a delivery-only conflicting layout escaped the native description"
    );
}

mod trail {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub enum Leaf {
        #[default]
        Map,
        Bridge,
    }
}
mod pass {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub enum Leaf {
        #[default]
        Track,
        Gate(u32),
    }
}
mod notes {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Notes {
        pub west: trail::Leaf,
        pub east: pass::Leaf,
    }
    components! { resources: [Notes] }
}
struct Leaves;
impl Game for Leaves {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(notes::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[test]
fn every_profile_names_where_two_layouts_of_one_name_are_held() {
    let text = "two types named `Leaf` have different layouts, at `Notes.west` and \
                `Notes.east`; give one a `#[data(name = \"…\")]` of its own";
    let refused = Sim::try_describe::<Leaves>().err().map(|e| e.to_string());
    assert_eq!(refused.as_deref(), Some(text));
    let panicked = std::panic::catch_unwind(Sim::describe::<Leaves>).unwrap_err();
    assert_eq!(
        panicked.downcast_ref::<String>().map(String::as_str),
        Some(text)
    );
}
