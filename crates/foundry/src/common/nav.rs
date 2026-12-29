#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Sandbox,
    Cats,
    Enemies,
    Stages,
    Seedtrack,
    Mods,
    Studio,
    Utilities,
    Prototype,
    Import,
    Files,
    Mining,
    Manual,
    Settings,
}

impl Page {
    pub const fn title(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Sandbox => "Sandbox",
            Self::Cats => "Cats",
            Self::Enemies => "Enemies",
            Self::Stages => "Stages",
            Self::Seedtrack => "Seedtrack",
            Self::Mods => "Mods",
            Self::Studio => "Studio",
            Self::Utilities => "Tools",
            Self::Prototype => "Prototype",
            Self::Import => "Import",
            Self::Files => "Files",
            Self::Mining => "Mining",
            Self::Manual => "Manual",
            Self::Settings => "Settings",
        }
    }
}

struct Group {
    title: &'static str,
    pages: &'static [Page],
}

const LEAD: Page = Page::Home;

const GROUPS: [Group; 4] = [
    Group { title: "Game", pages: &[Page::Sandbox, Page::Cats, Page::Enemies, Page::Stages, Page::Seedtrack] },
    Group { title: "Forge", pages: &[Page::Mods, Page::Studio, Page::Utilities, Page::Prototype] },
    Group { title: "Data", pages: &[Page::Import, Page::Files, Page::Mining] },
    Group { title: "App", pages: &[Page::Manual, Page::Settings] },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry<T> {
    pub title: &'static str,
    pub page: T,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot<T> {
    Tab(Entry<T>),
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelf<T> {
    pub title: &'static str,
    pub entries: Vec<Entry<T>>,
}

fn entries<T>(pages: &[Page], place: &impl Fn(Page) -> Option<T>) -> Vec<Entry<T>> {
    pages.iter().filter_map(|page| place(*page).map(|placed| Entry { title: page.title(), page: placed })).collect()
}

pub fn home<T>(place: impl Fn(Page) -> Option<T>) -> Vec<Shelf<T>> {
    GROUPS
        .iter()
        .map(|group| Shelf { title: group.title, entries: entries(group.pages, &place) })
        .filter(|shelf| !shelf.entries.is_empty())
        .collect()
}

pub fn pages<T>(place: impl Fn(Page) -> Option<T>) -> Vec<Entry<T>> {
    let mut listed = entries(&[LEAD], &place);

    listed.extend(home(place).into_iter().flat_map(|shelf| shelf.entries));
    listed
}

pub fn sidebar<T>(place: impl Fn(Page) -> Option<T>) -> Vec<Slot<T>> {
    let mut slots: Vec<Slot<T>> = entries(&[LEAD], &place).into_iter().map(Slot::Tab).collect();

    for shelf in home(place) {
        if !slots.is_empty() {
            slots.push(Slot::Rule);
        }

        slots.extend(shelf.entries.into_iter().map(Slot::Tab));
    }

    slots
}

#[cfg(test)]
mod tests {
    use super::{GROUPS, LEAD, Page, Slot, home, pages, sidebar};

    const EVERY: [Page; 15] = [
        Page::Home,
        Page::Sandbox,
        Page::Cats,
        Page::Enemies,
        Page::Stages,
        Page::Seedtrack,
        Page::Mods,
        Page::Studio,
        Page::Utilities,
        Page::Prototype,
        Page::Import,
        Page::Files,
        Page::Mining,
        Page::Manual,
        Page::Settings,
    ];

    // A page left out of every group would vanish from all three front ends at once.
    #[test]
    fn every_page_is_listed_exactly_once() {
        for page in EVERY {
            let seats = usize::from(page == LEAD) + GROUPS.iter().flat_map(|group| group.pages).filter(|listed| **listed == page).count();

            assert_eq!(seats, 1, "{} is listed {seats} times", page.title());
        }
    }

    // The website has nothing in Data and mobile has no Studio, so a group can lose
    // pages or go away whole. Neither may leave a stray rule or an empty heading.
    #[test]
    fn a_front_end_that_lacks_pages_gets_no_empty_group() {
        let kept = |page: Page| (!matches!(page, Page::Import | Page::Files | Page::Mining | Page::Studio)).then_some(page);
        let slots = sidebar(kept);

        assert_eq!(slots.first(), Some(&Slot::Tab(super::Entry { title: "Home", page: Page::Home })));
        assert!(!matches!(slots.last(), Some(Slot::Rule)));
        assert!(slots.windows(2).all(|pair| !matches!(pair, [Slot::Rule, Slot::Rule])));
        assert_eq!(slots.iter().filter(|slot| matches!(slot, Slot::Rule)).count(), 3);
        assert_eq!(home(kept).iter().map(|shelf| shelf.title).collect::<Vec<_>>(), ["Game", "Forge", "App"]);
    }

    // Settings tabs follow the sidebar, so the flat list has to be the sidebar minus its rules.
    #[test]
    fn the_flat_list_is_the_sidebar_without_its_rules() {
        let tabs: Vec<Page> = sidebar(Some).into_iter().filter_map(|slot| match slot {
            Slot::Tab(entry) => Some(entry.page),
            Slot::Rule => None,
        }).collect();

        assert_eq!(pages(Some).into_iter().map(|entry| entry.page).collect::<Vec<_>>(), tabs);
    }

    #[test]
    fn a_front_end_with_no_home_page_starts_without_a_rule() {
        let slots = sidebar(|page| (page != Page::Home).then_some(page));

        assert!(matches!(slots.first(), Some(Slot::Tab(entry)) if entry.page == Page::Sandbox));
    }
}
