use dioxus::prelude::*;

use super::{Cats, Enemies, Home, Manual, Mods, Sandbox, Settings, Shell, Stages, Studio};

#[derive(Clone, Debug, PartialEq, Routable)]
#[rustfmt::skip]
pub enum Route {
    #[layout(Shell)]
        #[route("/")]
        Home {},
        #[route("/cats/:..segments")]
        Cats { segments: Vec<String> },
        #[route("/enemies/:..segments")]
        Enemies { segments: Vec<String> },
        #[route("/stages/:..segments")]
        Stages { segments: Vec<String> },
        #[route("/mods")]
        Mods {},
        #[route("/studio")]
        Studio {},
        #[route("/sandbox")]
        Sandbox {},
        #[route("/manual")]
        Manual {},
        #[route("/settings")]
        Settings {},
}
