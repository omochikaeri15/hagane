use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};

pub const TITLE: &str = "Intended Use Case Notice";
pub const OKAY: &str = "Okay";
pub const IGNORE: &str = "Ignore";
pub const WAIT_SECONDS: u32 = 10;

const CONCERN: &str = "Hagane is a modding tool first, and is not intended to replace cat game in use, enjoyment, or legitimacy. \
It is recommended that you use this tool to play and test modded content exclusively. \
Sandbox cannot guarantee accuracy when compared to cat game; Hagane should not and will not be advertised as such.";
const REDIRECT: &str = " will redirect you to the \"Mods\" page, where you are able to enable a mod.";
pub const HOMEWARD: &str = " will redirect you to the Home page, where you can continue to use Hagane as normal.";
const SAFEGUARD: &str = " This pop-up remains as a safeguard and may appear again later.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Landing {
    #[default]
    Mods,
    Home,
}

impl Landing {
    pub fn of(barred: bool) -> Self {
        if barred { Self::Home } else { Self::Mods }
    }

    fn told(self) -> &'static str {
        match self {
            Self::Mods => REDIRECT,
            Self::Home => HOMEWARD,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reason {
    Unmodded,
    Unused,
}

pub struct Paragraph {
    pub lead: Option<&'static str>,
    pub body: String,
}

impl Reason {
    fn finding(self) -> &'static str {
        match self {
            Self::Unmodded => "no mod was enabled when initializing this stage",
            Self::Unused => "no modded game files were used in the initialization of this stage",
        }
    }

    pub fn paragraphs(self) -> [Paragraph; 4] {
        self.told(Landing::Mods)
    }

    fn told(self, landing: Landing) -> [Paragraph; 4] {
        [
            Paragraph { lead: None, body: format!("Looks like {}.", self.finding()) },
            Paragraph { lead: None, body: CONCERN.to_owned() },
            Paragraph { lead: Some(OKAY), body: [landing.told(), SAFEGUARD].concat() },
            Paragraph {
                lead: Some(IGNORE),
                body: format!(
                    " becomes available after {WAIT_SECONDS} seconds, allowing you to continue playing. \
                     This pop-up gets disabled and only appears again if its content changes."
                ),
            },
        ]
    }

    pub fn text(self, landing: Landing) -> String {
        self.told(landing)
            .iter()
            .map(|paragraph| paragraph.lead.map_or_else(|| paragraph.body.clone(), |lead| format!("**{lead}**{}", paragraph.body)))
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

pub fn agreement() -> String {
    let whole = [Reason::Unmodded, Reason::Unused].map(|reason| reason.text(Landing::Mods)).join("\n\n");

    format!("{:x}", Md5::digest(whole.as_bytes()))
}
