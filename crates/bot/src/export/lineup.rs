use foundry::common::files::formats;
use foundry::domains::sandbox::Config;
use foundry::domains::sandbox::base::Parts;
use foundry::domains::sandbox::loadout::{self as sheet, Sources};
use foundry::systems::loadout::{self, Format};
use foundry::systems::statblock::{PageFonts, build_lineup_image, lineup_png};

use crate::library::Library;
use crate::prose::Trouble;

const VERSION: &str = env!("HAGANE_GAME_VERSION");
const ITEMS: &str = "img019";
const PNG_MARK: &[u8] = b"\x89PNG";

pub(crate) enum Body {
    Text(String),
    Picture(Vec<u8>),
}

pub(crate) struct Made {
    pub(crate) format: Format,
    pub(crate) name: String,
    pub(crate) body: Body,
}

pub(crate) fn pictured(bytes: &[u8]) -> bool {
    bytes.starts_with(PNG_MARK)
}

pub(crate) fn fitting(bytes: &[u8]) -> Format {
    if pictured(bytes) { Format::Yaml } else { Format::Image }
}

pub(crate) fn convert(library: &Library, bytes: &[u8], format: Format) -> Result<Made, Trouble> {
    let text = loadout::text_of(bytes).ok_or(Trouble::BarePicture)?;
    let vault = &library.vault;
    let parts = Parts::load(&vault.vfs);
    let treasures = vault.vds.treasures.catalog(&vault.vfs);
    let stock = Config::default();
    let stocked = Sources { cats: &library.cats, config: &stock, parts: &parts, treasures: &treasures, global: library.context(), version: VERSION };
    let read = sheet::import(&text, &stocked, &library.settings).filter(|read| !read.lineup.slots.is_empty() || read.config.is_some()).ok_or(Trouble::NoLineup)?;
    let config = read.config.unwrap_or_default();
    let sources = Sources { config: &config, ..stocked };

    match format {
        Format::Image => {
            let data = sheet::picture(&read.lineup, &sources);
            let image = build_lineup_image(&library.settings.general.language_priority, &library.sheets, &formats::sheets(&vault.vfs, ITEMS), &data, &PageFonts::embedded())?;
            let name = loadout::named_file(&data.name, format).ok_or_else(|| "the lineup picture has no file name".to_owned())?;

            Ok(Made { format, name, body: Body::Picture(lineup_png(&image, &data)?) })
        }
        Format::Yaml | Format::WikiText => {
            let written = sheet::lineup(&read.lineup, &sources, format);
            let body = loadout::lineup_text(&written, format).ok_or_else(|| "the lineup has no text in that format".to_owned())?;
            let name = loadout::lineup_file_name(&written, format).ok_or_else(|| "the lineup text has no file name".to_owned())?;

            Ok(Made { format, name, body: Body::Text(body) })
        }
    }
}
