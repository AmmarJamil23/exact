#![cfg(debug_assertions)]

use exact_game_core::data::refusal::Argument;
use exact_game_core::*;
mod a {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 1)]
        pub x: u8,
        #[data(tag = 0)]
        pub y: u32,
    }
}
mod b {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 0)]
        pub y: u32,
        #[data(tag = 1)]
        pub x: u8,
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Args {
    left: a::Pair,
    right: b::Pair,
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
fn conflicting_nested_record_layouts_are_refused_before_setup() {
    let error = Sim::new::<Build>(Args::default(), 0, Identity::default()).err();
    assert!(error.is_some(), "ambiguous Pair names registered");
    let text = error.unwrap().to_string();
    assert!(
        text.contains("`Pair`") && text.contains("at `Args.left` and `Args.right`"),
        "{text}"
    );
}

mod same {
    use super::*;
    #[derive(Clone, Copy, Default, Data)]
    pub struct Pair {
        #[data(tag = 1)]
        pub x: u8,
        #[data(tag = 0)]
        pub y: u32,
    }
}
#[derive(Clone, Copy, Default, Data)]
struct Aliases {
    left: a::Pair,
    right: same::Pair,
}
struct Unambiguous;
impl Game for Unambiguous {
    type Args = Aliases;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &Aliases) {}
    fn tick(_: &mut World, _: &Input, _: &Aliases) {}
}
#[test]
fn equal_names_and_layouts_are_one_wire_record() {
    let sim = Sim::new::<Unambiguous>(Aliases::default(), 0, Identity::default()).unwrap();
    assert_eq!(
        Sim::load::<Unambiguous>(&sim.save()).unwrap().save(),
        sim.save()
    );
}

mod trail {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub enum Leaf {
        #[default]
        Map,
        Bridge,
    }
}
mod pass {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub enum Leaf {
        #[default]
        Track,
        Gate(u32),
    }
}
mod renamed {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "pass.Leaf")]
    pub enum Leaf {
        #[default]
        Track,
        Gate(u32),
    }
}
mod third {
    use super::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    pub enum Leaf {
        #[default]
        Shore,
    }
}
mod notes {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub struct Notes {
        pub west: trail::Leaf,
        pub middle: trail::Leaf,
        pub east: pass::Leaf,
        pub north: third::Leaf,
    }
    components! { resources: [Notes] }
}
mod trip {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub enum Step {
        Walk { leaf: Option<trail::Leaf> },
        Ride(#[data(tag = 3)] [data::Seq<pass::Leaf, 2>; 1]),
    }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub struct Trip {
        pub step: Step,
    }
    components! { resources: [Trip] }
}
mod kept {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "log.Kept")]
    pub struct Kept {
        pub leaf: trail::Leaf,
    }
    components! { saved: [pass::Leaf], resources: [Kept] }
}
mod distinct {
    use super::*;
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    pub struct Notes {
        pub west: trail::Leaf,
        pub east: renamed::Leaf,
    }
    components! { resources: [Notes] }
}
/// Arguments whose fields have no names, as in a shape decoded from bytes.
#[derive(Clone, Copy, Default)]
struct Unnamed;
impl Data for Unnamed {
    fn encode(&self, _: &mut data::Writer) {}
    fn decode(_: &mut data::Reader) -> Result<Self, data::DecodeError> {
        Ok(Unnamed)
    }
    fn shape() -> data::Shape {
        let field = |tag, shape| data::Field {
            tag,
            name: "",
            shape,
            default: None,
        };
        data::Shape::Record(data::Record {
            id: 0x5eed,
            name: "Unnamed",
            fields: vec![
                field(4, trail::Leaf::shape()),
                field(5, pass::Leaf::shape()),
            ],
            retired: Default::default(),
        })
    }
}
struct Listed<const C: u8>;
impl<const C: u8> Game for Listed<C> {
    type Args = ();
    fn registration() -> Registration {
        match C {
            0 => Registration::new().list(notes::list()),
            1 => Registration::new().list(trip::list()),
            2 => Registration::new().list(kept::list()),
            _ => Registration::new().list(distinct::list()),
        }
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
struct Unlisted;
impl Game for Unlisted {
    type Args = Unnamed;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &Unnamed) {}
    fn tick(_: &mut World, _: &Input, _: &Unnamed) {}
}

fn conflict(error: Option<SimError>) -> (String, Vec<Argument>) {
    match error {
        Some(SimError::InitialContent(f)) if f.data.code == "E0146" => {
            (f.to_string(), f.data.arguments)
        }
        other => panic!("not a layout conflict: {other:?}"),
    }
}
fn paths<const C: u8>() -> Vec<Argument> {
    conflict(Sim::new::<Listed<C>>((), 0, Identity::default()).err()).1
}

#[test]
fn conflicting_layouts_are_refused_with_the_path_to_each() {
    let path = |s: &str| Argument::Owned(s.into());
    let (text, arguments) = conflict(Sim::new::<Listed<0>>((), 0, Identity::default()).err());
    assert_eq!(
        text,
        "two types named `Leaf` have different layouts, at `Notes.west` and `Notes.east`; \
         give one a `#[data(name = \"…\")]` of its own"
    );
    assert_eq!(
        arguments,
        [
            Argument::Text("Leaf"),
            path("Notes.west"),
            path("Notes.east")
        ]
    );
    let load = Sim::load::<Listed<0>>(&[]).err();
    let Some(LoadError::Registration(registration)) = load else {
        panic!("{load:?}")
    };
    assert_eq!(conflict(Some(registration)).1, arguments);
    let trip = [path("Trip.step.Walk.leaf"), path("Trip.step.Ride.0")];
    assert_eq!(paths::<1>()[1..], trip);
    assert_eq!(
        paths::<2>()[1..],
        [path("Leaf"), path(r#"resource "log.Kept".leaf"#)]
    );
    let unnamed = conflict(Sim::new::<Unlisted>(Unnamed, 0, Identity::default()).err());
    assert_eq!(unnamed.1[1..], [path("Args.4"), path("Args.5")]);
    assert!(Sim::new::<Listed<3>>((), 0, Identity::default()).is_ok());
}

mod shadow {
    use super::*;
    #[derive(Clone, Copy, Data)]
    pub struct Args {
        pub left: b::Pair,
    }
    components! { resources: [Args] }
}

#[test]
fn a_resource_named_args_is_distinct_from_the_arguments() {
    struct Shadow;
    impl Game for Shadow {
        type Args = Aliases;
        fn registration() -> Registration {
            Registration::new().list(shadow::list())
        }
        fn setup(_: &mut World, _: &Aliases) {}
        fn tick(_: &mut World, _: &Input, _: &Aliases) {}
    }
    let error = Sim::try_describe::<Shadow>().unwrap_err().to_string();
    assert!(
        error.contains(r#"at `Args.left` and `resource "Args".left`"#),
        "{error}"
    );
}
