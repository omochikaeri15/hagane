use codex::combat::orb::{BERSERKER, CASH_BACK, COOLDOWN, COST_DOWN};
use codex::combat::{Entity, Foe, Hits, Identity, Mode as Gauge, Switch, Switches};
use foundry::systems::combat::lens::Lens;

use crate::export::render::{Clip, Format};
use crate::request::fuzzy::CLOSENESS;
use crate::request::grammar::stats::{LEVEL_HINT, MAGNIFICATION_HINT, STATS_HINT};
use crate::store::update::Line;
use crate::request::grammar::versus::{Bout, ENEMY_VERSUS_HINT, HITS_HINT, SWITCH_WORDS, switch_of};

use super::*;

fn orb(slot: Option<usize>, words: &str) -> OrbAsk {
    OrbAsk { slot, words: words.split_whitespace().map(str::to_owned).collect() }
}

// Orbs go with the talents: each orb word starts the next one, filled in display order, and a level still counts.
#[test]
fn orbs_ride_along_with_the_talents() {
    let read = stats("bahamut t all orb S Red Attack Up o cash back -l 50");

    assert_eq!(read.orbs, [orb(None, "S Red Attack Up"), orb(None, "cash back")]);
    assert_eq!((read.talents, read.level.as_deref()), (Some(vec![Talent::All]), Some("50")));

    let pinned = stats("25 -t o2 dodge orb 1 cash back");

    assert_eq!(pinned.orbs, [orb(Some(1), "dodge"), orb(Some(0), "cash back")]);
    assert_eq!(pinned.talents, None, "orbs alone leave the talents as they are");
    assert_eq!(stats("25 -t 10 orb1 metal killer").orbs, [orb(Some(0), "metal killer")]);
    assert_eq!(stats("25 -t all o:berserker s o2: cash back").orbs, [orb(None, "berserker s"), orb(Some(1), "cash back")], "a colon starts an orb too");
    assert!(parse("25 -2", Kind::Cat).is_err(), "the old orb flags are gone");
    assert!(matches!(parse("25 attack -r -1 30", Kind::Cat).unwrap().want, Want::Motion(_)), "a negative frame stays a frame");
}

// The block, the switches, the hits and the mode all ride in a button, and a lens with none switched keeps the short tag.
#[test]
fn the_lens_travels_in_a_button() {
    let lens = Lens { mode: Gauge::Maximum, hits: Hits::All, switches: Switches::default().set(Switch::Strengthen, true).set(Switch::Surge, false), spirit: Switches::default(), versus: true };
    let spirited = Lens { spirit: Switches::default().set(Switch::Weaken, true).set(Switch::Surge, false), ..lens };
    let lent = Lens { switches: Switches::default(), ..spirited };

    assert_eq!(lens_tagged(&lens_tag(lens)), Some(lens));
    assert_eq!((lens_tagged(&lens_tag(spirited)), lens_tagged(&lens_tag(lent))), (Some(spirited), Some(lent)), "the spirit's switches ride along, with or without the cat's own");
    assert_eq!((lens_tag(Lens::default()).as_str(), lens_tagged("ias")), ("ias", Some(Lens::default())));
    assert_eq!(lens_tagged("as"), None, "an id without its block is refused");
    assert_eq!(SWITCH_WORDS.iter().map(|(switch, word)| switch_of(word) == Some(*switch)).collect::<Vec<_>>(), [true; 11], "every word reads back as its switch");
    assert_eq!(["b", "A", "m"].map(gauge_of), [Some(Gauge::Base), Some(Gauge::Average), Some(Gauge::Maximum)], "each mode has a one-letter form");
}

// Phones turn a typed double dash into an em or en dash, so a word that starts with one reads as a flag.
#[test]
fn a_long_dash_reads_as_a_double_dash() {
    assert_eq!(parse("25 a walk —format gif —loop", Kind::Cat).unwrap(), parse("25 a walk --format gif --loop", Kind::Cat).unwrap());
    assert_eq!(parse("25 —versus red s b —interactive-off", Kind::Cat).unwrap(), parse("25 --versus red s b --interactive-off", Kind::Cat).unwrap());
    assert_eq!(parse("cyclops —search", Kind::Enemy).unwrap(), parse("cyclops --search", Kind::Enemy).unwrap());
    assert_eq!(place("r 1 2 —crowns 2").unwrap(), place("r 1 2 --crowns 2").unwrap());
    assert_eq!(tune("korea —boss").unwrap(), tune("korea --boss").unwrap());
    assert_eq!(scenery("12 —seed 7 —format webp").unwrap(), scenery("12 --seed 7 --format webp").unwrap());
    assert_eq!(parse("25 a walk –format gif –loop", Kind::Cat).unwrap(), parse("25 a walk --format gif --loop", Kind::Cat).unwrap());
    assert_eq!(spelled("a—b — c —1 —x a–b – –2 –y"), "a—b — c —1 --x a–b – –2 --y", "only a dash that starts a word and runs into letters");
}

// The search flag can sit anywhere after the name, and what is left is what gets asked of the pick.
#[test]
fn search_keeps_the_rest_of_the_request() {
    let read = parse("cyclops --search a walk -x gif", Kind::Enemy).unwrap();
    let late = parse("bahamut cat -f normal -l 30 -s", Kind::Cat).unwrap();

    assert_eq!((read.unit, read.search, read.tail.as_str()), (Unit::Name("cyclops".to_owned()), Some(CLOSENESS), "a walk -x gif"));
    assert!(matches!(read.want, Want::Motion(_)));
    assert_eq!((late.unit, late.search, late.tail.as_str(), late.form), (Unit::Name("bahamut cat".to_owned()), Some(CLOSENESS), "-l 30 -f 1", Some(0)), "the form rides at the end of what a pick replays");
    assert_eq!(parse("bahamut cat", Kind::Cat).unwrap().search, None);

    let loose = parse("cyclops 3d -s 70 a walk", Kind::Enemy).unwrap();

    assert_eq!((loose.unit, loose.search, loose.tail.as_str()), (Unit::Name("cyclops 3d".to_owned()), Some(70), "a walk"), "a number right after the flag is how close a name must be");
    assert_eq!(parse("cyclops --search 500%", Kind::Enemy).unwrap().search, Some(100));
    assert_eq!(parse("cyclops --search 0", Kind::Enemy).unwrap().search, Some(1));
    assert_eq!(parse("25 --search", Kind::Cat), Err(SEARCH_HINT.to_owned()));
    assert_eq!(parse("25-3 a walk", Kind::Cat).unwrap().tail, "a walk", "a pick is replayed as an ID with the same tail");
}

// A model is a single picture, so it takes the picture flags and refuses the ones about time.
#[test]
fn a_model_takes_no_frames_or_loop() {
    let motion = |text: &str| match parse(text, Kind::Cat).map(|request| request.want) {
        Ok(Want::Motion(motion)) => Ok(motion),
        Ok(Want::Stats(_)) => Err("read as stats".to_owned()),
        Err(reason) => Err(reason),
    };
    let model = motion("25 m -x gif -b -c -u 40").unwrap();

    assert_eq!((model.clip, model.format, model.background, model.overlays.combat, model.cull), (Clip::Model, Some(Format::Gif), true, true, Some(40)));
    assert_eq!(motion("25 --cull 40").unwrap().cull, Some(40), "the short flag alone is enough to mean an animation");
    assert_eq!(motion("25 -u 15").unwrap().cull, Some(15));
    assert_eq!(motion("bahamut cat a model").unwrap().clip, Clip::Model);
    assert_eq!(motion("25 model").unwrap().clip, Clip::Model);
    assert!(motion("25 model -r 0~10").unwrap_err().contains("--range"));
    assert!(motion("25 m -e").unwrap_err().contains("--loop"));
}

// Attack is the default clip, so naming it or leaving it out is one request, and one cached file.
#[test]
fn a_default_clip_reads_the_same_named_or_not() {
    let short = parse("gigapult a -c", Kind::Cat).unwrap();
    let long = parse("gigapult a a -c", Kind::Cat).unwrap();

    assert_eq!((&short.unit, &short.want), (&long.unit, &long.want));
    assert!(matches!(short.want, Want::Motion(Motion { clip: Clip::Attack, overlays: Overlays { combat: true, rig: false, world: false, origin: false }, .. })));
}

// Audio and backgrounds only go by ID, written bare or the way the game names the file.
#[test]
fn tracks_and_backgrounds_go_by_id() {
    let track = |text: &str| match tune(text) {
        Ok(Tune::Track(id, _)) => Some(id),
        _ => None,
    };
    let themed = |text: &str| match tune(text) {
        Ok(Tune::Place(request, boss)) => Some((request.unit, boss, request.search)),
        _ => None,
    };

    assert_eq!((track("5"), track("005"), track("snd005"), track("SND005.ogg"), track("009.ogg")), (Some(5), Some(5), Some(5), Some(5), Some(9)));
    assert!(tune("").is_err() && tune("5 -b").is_err() && tune("-b").is_err());
    assert_eq!(themed("earthshaker"), Some((Unit::Name("earthshaker".to_owned()), false, None)));
    assert_eq!(themed("sleeping lion --boss"), Some((Unit::Name("sleeping lion".to_owned()), true, None)));
    assert_eq!(themed("-b moon -s 70"), Some((Unit::Name("moon".to_owned()), true, Some(70))));
    assert_eq!(themed("5 6"), Some((Unit::Name("5 6".to_owned()), false, None)), "more than one word is a name");
    assert_eq!(themed("N000-07 -b"), Some((Unit::Code("N000-07".to_owned()), true, None)));
    assert!(tune("earthshaker -c 2").is_err(), "the music does not change with the crowns");

    let plain = scenery("12").unwrap();
    let full = scenery("bg012 -e 7 -r 30~90 -x gif -q 90 -p 20").unwrap();

    assert_eq!(plain, Scenery { subject: Backing::Id(12, "12".to_owned()), seed: None, range: None, offset: None, size: None, format: None, quality: None, compression: None });
    assert_eq!(full, Scenery { subject: Backing::Id(12, "bg012".to_owned()), seed: Some(7), range: Some((30, 90)), offset: None, size: None, format: Some(Format::Gif), quality: Some(90), compression: Some(20) });

    let staged = |text: &str| match scenery(text).map(|scenery| (scenery.subject, scenery.format)) {
        Ok((Backing::Place(request), format)) => Some((request.unit, request.search, request.tail, format)),
        _ => None,
    };

    assert_eq!(staged("sleeping lion -x gif -d 800x600"), Some((Unit::Name("sleeping lion".to_owned()), None, "-x gif -d 800x600".to_owned(), Some(Format::Gif))));
    assert_eq!(staged("moon -s 70 -e 7"), Some((Unit::Name("moon".to_owned()), Some(70), "-e 7".to_owned(), None)));
    assert_eq!(staged("1 + 2 = Tor"), Some((Unit::Name("1 + 2 = Tor".to_owned()), None, String::new(), None)));
    assert_eq!(staged("N 0 7 -x webp").map(|read| read.0), Some(Unit::Code("N000-07".to_owned())));
    assert!(scenery("12 -s").is_err() && scenery("moon -c 2").is_err());

    let framed = |text: &str| scenery(text).map(|scenery| (scenery.offset, scenery.size));

    assert_eq!(framed("12 -o 100 -50 -d 800 600"), Ok((Some((100, -50)), Some((800, 600)))));
    assert_eq!(framed("12 --dimensions 800x600 --offset -200,0"), Ok((Some((-200, 0)), Some((800, 600)))));
    assert_eq!(framed("12 -d 800×600 -x gif"), Ok((None, Some((800, 600)))));
    assert!(framed("12 -d 800").is_err() && framed("12 -d -800 600").is_err() && framed("12 -o 100").is_err() && framed("12 -d wide").is_err());
    assert_eq!(scenery("12 --seed 7 --range 30 90").unwrap().range, Some((30, 90)));
    assert!(scenery("").is_err() && scenery("-e 7").is_err() && scenery("12 -e").is_err() && scenery("12 -e -3").is_err());
}

// A stage goes by its name, with the crowns after it, or by the code a pick list hands back.
#[test]
fn a_stage_takes_a_name_and_crowns() {
    let read = |text: &str| parse(text, Kind::Stage).map(|request| (request.unit, request.crowns, request.search, request.tail));

    assert_eq!(read("earthshaker"), Ok((Unit::Name("earthshaker".to_owned()), None, None, String::new())));
    assert_eq!(read("return of terror -c 3"), Ok((Unit::Name("return of terror".to_owned()), Some(3), None, "-c 3".to_owned())));
    assert_eq!(read("sleeping lion --crowns 4 -s 70"), Ok((Unit::Name("sleeping lion".to_owned()), Some(4), Some(70), "--crowns 4".to_owned())));
    assert_eq!(read("N000-07 -c 2"), Ok((Unit::Code("N000-07".to_owned()), Some(2), None, "-c 2".to_owned())));
    assert_eq!(read("Space009-11").map(|read| read.0), Ok(Unit::Code("Space009-11".to_owned())));
    assert!(read("").is_err() && read("-c 2").is_err() && read("lion -c").is_err() && read("lion -c 5").is_err() && read("lion -c 2 extra").is_err());
    assert!(read("N000-07 -s").is_err());
    // A stage's ID is its prefix, map and stage, spaced or joined any way, padded or not, and a file's prefix finds its category.
    let code = |text: &str| read(text).ok().and_then(|read| match read.0 {
        Unit::Code(code) => Some(code),
        _ => None,
    });

    for typed in ["R 001 02", "R 1 2", "r-1-2", "R_001_02", "R001-02", "r1 2", "RR 1 2", "rr001_02"] {
        assert_eq!(code(typed).as_deref(), Some("R001-02"), "{typed}");
    }

    assert_eq!((code("RN 0 7"), code("EX070_09"), code("space 9 47i"), code("ec 0 47"), code("RNA 35 5")), (Some("N000-07".to_owned()), Some("RE070-09".to_owned()), Some("Space009-47i".to_owned()), Some("EC000-47".to_owned()), Some("NA035-05".to_owned())));
    assert_eq!(read("R 1 2 -c 3").map(|read| (read.0, read.1)), Ok((Unit::Code("R001-02".to_owned()), Some(3))));
    // The names players use for the three legend sagas work as prefixes too.
    assert_eq!((code("ZL 24 2"), code("sol-0-7"), code("UL35 5"), code("zl024_02i")), (Some("ND024-02".to_owned()), Some("N000-07".to_owned()), Some("NA035-05".to_owned()), Some("ND024-02i".to_owned())));
    // A map's ID is the same without the stage, and a stage's ID is never mistaken for one.
    let map = |text: &str| match parse(text, Kind::Map).map(|request| (request.unit, request.crowns)) {
        Ok((Unit::Code(code), crowns)) => Some((code, crowns)),
        _ => None,
    };

    for typed in ["R 100", "R-100", "r_100", "R100", "RR 100"] {
        assert_eq!(map(typed), Some(("R100".to_owned(), None)), "{typed}");
    }

    assert_eq!((map("RN 0 -c 3"), map("space 9"), map("EX 26")), (Some(("N000".to_owned(), Some(3))), Some(("Space009".to_owned(), None)), Some(("RE026".to_owned(), None))));
    assert_eq!((map("ZL 24"), map("SOL 0 -c 3"), map("ul35")), (Some(("ND024".to_owned(), None)), Some(("N000".to_owned(), Some(3))), Some(("NA035".to_owned(), None))));
    assert_eq!((map("space 9i"), map("Z009I"), map("space i")), (Some(("Space009i".to_owned(), None)), Some(("Z009i".to_owned(), None)), None), "a trailing i is the invaded map");
    assert!(map("R 1 2").is_none() && code("R 100").is_none() && map("Tor 1").is_none() && map("100").is_none());
    assert_eq!(parse("the legend begins -c 2", Kind::Map).map(|request| (request.unit, request.crowns, request.tail)), Ok((Unit::Name("the legend begins".to_owned()), Some(2), "-c 2".to_owned())));
    assert!(code("25-3").is_none() && code("N000").is_none() && code("li'l-cat").is_none() && code("Tor 1 2").is_none() && code("1 + 2 = Tor").is_none() && code("N 1 2 3").is_none() && code("Space009-i").is_none());
}

fn stats(text: &str) -> Stats {
    match parse(text, Kind::Cat).map(|request| request.want) {
        Ok(Want::Stats(stats)) => stats,
        other => panic!("{text} gave {other:?}"),
    }
}

fn motion(text: &str) -> Motion {
    match parse(text, Kind::Cat).map(|request| request.want) {
        Ok(Want::Motion(motion)) => motion,
        other => panic!("{text} gave {other:?}"),
    }
}

#[test]
fn ids_take_a_form_by_number_or_letter() {
    assert_eq!(parse("25-3", Kind::Cat).map(|request| request.unit), Ok(Unit::Id(25, Some(2))));
    assert_eq!(parse("25_u", Kind::Cat).map(|request| request.unit), Ok(Unit::Id(25, Some(3))));
    assert_eq!(parse("25 s", Kind::Cat).map(|request| request.unit), Ok(Unit::Id(25, None)));
    assert_eq!(parse("763", Kind::Enemy).map(|request| request.unit), Ok(Unit::Id(763, None)));

    // An ID ending in e is an enemy's, the way its statblock writes it, and never a cat's Evolved form.
    for typed in ["763-e", "763_e", "763-E", "0763_E"] {
        assert_eq!(parse(typed, Kind::Enemy).map(|request| request.unit), Ok(Unit::Id(763, None)), "{typed}");
        assert!(parse(typed, Kind::Cat).is_err_and(|reason| reason.contains("enemy's ID")), "{typed}");
        assert!(names_an_enemy(typed) && names_an_enemy(&format!("{typed} a attack")));
    }

    assert_eq!(parse("763-e -m 400%", Kind::Enemy).map(|request| request.want), Ok(Want::Stats(Stats { magnification: Some((400, 400)), ..Stats::default() })));
    assert_eq!((parse("25-c", Kind::Cat).map(|request| request.unit), parse("25_2", Kind::Cat).map(|request| request.unit)), (Ok(Unit::Id(25, Some(1))), Ok(Unit::Id(25, Some(1)))));
    assert_eq!(parse("25 -f e", Kind::Cat).map(|request| (request.unit, request.form)), Ok((Unit::Id(25, None), Some(1))));
    assert!(!names_an_enemy("763") && !names_an_enemy("25-3") && !names_an_enemy("e-763") && !names_an_enemy("elder-e"));
    assert!(parse("763-3", Kind::Enemy).map(|request| request.unit) != Ok(Unit::Id(763, None)));
}

// The game writes IDs padded to three digits, so people copy them that way.
#[test]
fn zero_padded_ids_read_as_numbers() {
    assert_eq!(parse("002", Kind::Cat).map(|request| request.unit), Ok(Unit::Id(2, None)));
    assert_eq!(parse("002-3", Kind::Cat).map(|request| request.unit), Ok(Unit::Id(2, Some(2))));
    assert_eq!(parse("002_s", Kind::Cat).map(|request| request.unit), Ok(Unit::Id(2, Some(2))));
    assert_eq!(parse("002", Kind::Enemy).map(|request| request.unit), Ok(Unit::Id(2, None)));
}

#[test]
fn a_name_runs_until_what_is_wanted() {
    assert_eq!(parse("jamiera cat s -l 30", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("jamiera cat".to_owned())));
    assert_eq!(stats("jamiera cat s -l 30").level.as_deref(), Some("30"));
    assert_eq!(parse("jamiera cat s 30", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("jamiera cat s 30".to_owned())), "a bare number is part of a name, so the s before it is too");
    assert_eq!(motion("crazed bahamut a attack").clip, Clip::Attack);
    assert_eq!(motion("25 attack").clip, Clip::Attack);
}

// A word that is also a clip name stays part of a name; only s, stats, a and anim end one.
#[test]
fn clip_words_inside_a_name_stay_in_it() {
    assert_eq!(parse("dig attack cat", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("dig attack cat".to_owned())));
    assert_eq!(parse("dig attack cat a walk", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("dig attack cat".to_owned())));
}

// The flag is the only way to give a level, and its value is never glued on.
#[test]
fn a_level_goes_after_its_flag() {
    for text in ["25 -l 50+70", "25 s --level 50+70", "25 -L 50+70", "25 d -l 50+70"] {
        assert_eq!(stats(text).level.as_deref(), Some("50+70"), "{text}");
    }

    for text in ["25 lv50", "25 l 50", "25 level 50", "25 50+70", "25 45", "25 -l50", "25 --level50", "25 -l", "25 -l lv50", "25 -lv 50"] {
        assert!(parse(text, Kind::Cat).is_err(), "{text}");
    }

    assert_eq!(parse("25 -l x", Kind::Cat).map(|request| request.unit), Err(LEVEL_HINT.to_owned()));
    assert_eq!(parse("bahamut lv50", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("bahamut lv50".to_owned())), "an old mark is just a word now");
    assert_eq!(parse("bahamut 45", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("bahamut 45".to_owned())));
    assert!(parse("akaza -l 50", Kind::Enemy).is_err(), "enemies go by magnification");
}

#[test]
fn talents_take_presets_numbers_and_names() {
    assert_eq!(stats("25 s -t all").talents, Some(vec![Talent::All]));
    assert_eq!(stats("25 s -t none").talents, Some(vec![Talent::None]));
    assert_eq!(stats("25 s -t a n").talents, Some(vec![Talent::All, Talent::None]));
    assert_eq!(stats("25 s --talents 10 10 5").talents, Some(vec![Talent::Level(10), Talent::Level(10), Talent::Level(5)]));
    assert_eq!(stats("25 s -t u Attack-Buff 5").talents, Some(vec![Talent::Ultra, Talent::Named("Attack Buff".to_owned(), Some(5))]));
    assert_eq!(
        stats("25 s -t all Attack Buff 5 Resist Weaken 3 Toxic").talents,
        Some(vec![Talent::All, Talent::Named("Attack Buff".to_owned(), Some(5)), Talent::Named("Resist Weaken".to_owned(), Some(3)), Talent::Named("Toxic".to_owned(), None)])
    );
}

// Negative frames are why the range uses a tilde and not a dash.
#[test]
fn ranges_read_negatives() {
    assert_eq!(motion("25 a attack -r -10~40").range, Some((-10, 40)));
    assert_eq!(motion("25 a kb --range -5 5").range, Some((-5, 5)));
    assert!(parse("25 a sh -r 0~10", Kind::Cat).is_err());
}

// One number is that frame alone, whatever comes after it.
#[test]
fn a_lone_range_number_is_a_single_frame() {
    assert_eq!(motion("25 a attack -r 12").range, Some((12, 12)));
    assert_eq!(motion("25 a walk --range -4 -x webp").range, Some((-4, -4)));
    assert_eq!((motion("25 -r 7 -b").range, motion("25 -r 7 -b").background), (Some((7, 7)), true));
    assert_eq!(scenery("12 -r 40 -x gif").unwrap().range, Some((40, 40)));
    assert!(parse("25 a walk -e -r 30", Kind::Cat).is_ok(), "a loop search still reads it, as a window of one frame");
    assert!(parse("25 a attack -r", Kind::Cat).is_err() && parse("25 a attack -r soon", Kind::Cat).is_err());
}

fn known(lookup: Lookup<'_>) -> Option<Foe> {
    let carrying = |labels: &[Identity]| Some(labels.iter().fold(Foe::default(), |foe, label| foe.with(*label)));

    match lookup {
        Lookup::Named("teacher bear") | Lookup::Numbered(12) => carrying(&[Identity::TraitRed, Identity::TraitWitch]),
        Lookup::Named("red cyclone") => carrying(&[Identity::TraitFloating]),
        Lookup::Close("cyclon") => carrying(&[Identity::TraitAngel]),
        _ => None,
    }
}

fn picked(text: &str) -> Result<Versus, String> {
    versus_of(&text.split_whitespace().collect::<Vec<_>>(), &known).map(|(versus, _)| versus)
}

fn labels(text: &str) -> Result<Vec<Identity>, String> {
    picked(text).map(|held| held.foe.labels().collect())
}

// Traits are read by name or by the start of one, and Metal is never part of a group word.
#[test]
fn versus_reads_trait_names() {
    assert_eq!(labels("red Metal"), Ok(vec![Identity::TraitRed, Identity::TraitMetal]));
    assert_eq!(labels("flo, zom,dark white baron"), Ok(vec![Identity::TraitFloating, Identity::TraitDark, Identity::TraitZombie, Identity::TraitTraitless, Identity::TraitColossus]));
    assert_eq!(labels("all").map(|held| (held.len(), held.contains(&Identity::TraitMetal))), Ok((Foe::LABELS.len() - 1, false)));
    assert_eq!(labels("all metal").map(|held| held.len()), Ok(Foe::LABELS.len()));
    assert_eq!(labels("traits").map(|held| (held.len(), held.contains(&Identity::TraitTraitless), held.contains(&Identity::TraitWitch))), Ok((9, true, false)));
    assert_eq!(labels("subtrait"), Ok(vec![Identity::TraitWitch, Identity::TraitEva, Identity::TraitColossus, Identity::TraitBehemoth, Identity::TraitSage]));
    assert_eq!(labels("traits subtraits"), labels("all"), "the two halves make all");
    assert_eq!(labels("red none"), Ok(Vec::new()));
    assert_eq!(labels(""), Ok(Vec::new()));
    assert_eq!(picked("a"), Err("a".to_owned()), "angel, alien and aku all start that way");

    let every = Versus { foe: Foe::from_bits(u16::MAX), aimed: true };
    let offered: Vec<String> = [TARGETS].into_iter().chain(Foe::LABELS.into_iter().map(trait_word)).map(str::to_owned).collect();

    assert_eq!(versus_picked(&offered), every, "every trait the panel offers is read back");
    assert_eq!(versus_picked(&offered[3..5]), Versus { foe: Foe::default().with(Identity::TraitDark).with(Identity::TraitMetal), aimed: false });
    assert_eq!(Versus::from_bits(every.bits()), every);
}

// An enemy brings all of its traits. A whole name wins over a trait word inside it, and words
// that are neither are looked up together as one close name.
#[test]
fn versus_reads_enemies() {
    assert_eq!(labels("Teacher Bear metal"), Ok(vec![Identity::TraitRed, Identity::TraitMetal, Identity::TraitWitch]));
    assert_eq!(labels("red cyclone"), Ok(vec![Identity::TraitFloating]), "not Red and then something called cyclone");
    assert_eq!(labels("cyclon red"), Ok(vec![Identity::TraitRed, Identity::TraitAngel]));
    assert_eq!(labels("12-e"), Ok(vec![Identity::TraitRed, Identity::TraitWitch]));
    assert_eq!(picked("red purple haze"), Err("purple haze".to_owned()));
    assert_eq!(picked("purple red"), Err("purple".to_owned()));
}

// "targets" stands for whatever the cat has something for, worked out from the stats being drawn, never Metal.
#[test]
fn targets_follow_the_cat() {
    let chosen = picked("Targets red").unwrap();
    let cat = Entity { trait_dark: 1, trait_metal: 1, witch_killer: 1, ..Entity::default() };

    assert_eq!(chosen, Versus { foe: Foe::default().with(Identity::TraitRed), aimed: true });
    assert_eq!(chosen.against(&cat).labels().collect::<Vec<_>>(), [Identity::TraitRed, Identity::TraitDark, Identity::TraitWitch]);
    assert_eq!(picked("target").map(|held| held.against(&Entity::default()).is_empty()), Ok(true), "a cat with nothing to target is drawn as it is");
    assert_eq!(picked("targets none"), Ok(Versus::default()));
    assert_ne!(picked("targeted"), Ok(Versus::default()));
    assert_eq!(versus_picked(&[TARGETS.to_owned(), "red".to_owned()]), chosen);
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

// The flag says stats, so it never turns a request into an animation, and it takes everything up to the next flag.
// Hits and stats are read here; traits, enemies and abilities wait for the game data.
#[test]
fn versus_is_a_stats_flag() {
    let versus = |text: &str, kind: Kind| parse(text, kind).map(|request| match request.want {
        Want::Stats(stats) => stats.versus,
        Want::Motion(_) => None,
    });
    let set = |matchup: Matchup| Ok(Some(Bout::Set(matchup)));

    assert_eq!(versus("bahamut cat -v red metal", Kind::Cat), set(Matchup { words: words("red metal"), ..Matchup::default() }));
    assert_eq!(versus("25 -l 50 --versus teacher bear -i", Kind::Cat), set(Matchup { words: words("teacher bear"), ..Matchup::default() }));
    assert_eq!(versus("25 -v red relic hits all stats base strengthen", Kind::Cat), set(Matchup { gauge: Some(Gauge::Base), hits: Some(Hits::All), words: words("red relic strengthen"), ..Matchup::default() }));
    assert_eq!(versus("25 -v h 2 s m ask", Kind::Cat), set(Matchup { ask: true, gauge: Some(Gauge::Maximum), hits: Some(Hits::Only(1)), words: Vec::new() }));
    assert_eq!(versus("25 --versus", Kind::Cat), set(Matchup { ask: true, ..Matchup::default() }));
    assert_eq!((versus("25", Kind::Cat), versus("25 -v", Kind::Cat), versus("25 --versus-off", Kind::Cat)), (Ok(None), Ok(Some(Bout::Flip)), Ok(Some(Bout::Off))));
    assert!(versus("25 --versus-off red", Kind::Cat).is_err());
    assert!(versus("25 -v hits", Kind::Cat).is_err_and(|reason| reason == HITS_HINT));
    assert!(versus("25 -v stats most", Kind::Cat).is_err_and(|reason| reason == STATS_HINT));
    assert_eq!(versus("akaza -v crit mini wave hits all", Kind::Enemy), set(Matchup { hits: Some(Hits::All), words: words("crit mini wave"), ..Matchup::default() }));
    assert!(versus("akaza -v red", Kind::Enemy).is_err_and(|reason| reason == ENEMY_VERSUS_HINT), "enemies have no traits to be measured against");
}

// No flag follows the Mode setting, a short -v turns it around, and the long ones say outright.
#[test]
fn the_versus_flags_follow_the_setting() {
    let asked = || Stance::Versus(Matchup { ask: true, ..Matchup::default() });

    assert_eq!((stance(None, false), stance(None, true)), (Stance::Info, Stance::Versus(Matchup::default())));
    assert_eq!((stance(Some(Bout::Flip), false), stance(Some(Bout::Flip), true)), (asked(), Stance::Info));
    assert_eq!((stance(Some(Bout::Off), false), stance(Some(Bout::Off), true)), (Stance::Info, Stance::Info));
    assert_eq!(stance(Some(Bout::Set(Matchup { ask: true, ..Matchup::default() })), true), asked());
}

// Ability words in isolation are switches, read beside the traits and enemies, two-word names included.
#[test]
fn versus_reads_abilities_beside_traits() {
    let read = versus_of(&["red", "strengthen", "mini", "wave", "orb", "2", "teacher", "bear"], &known);

    assert_eq!(read.map(|(versus, asked)| (versus.foe.labels().collect::<Vec<_>>(), asked.own)), Ok((vec![Identity::TraitRed, Identity::TraitWitch], vec![Switch::Strengthen, Switch::Wave, Switch::Orb2])));
    assert_eq!(switches_of(&words("savage blow crits o")), Ok(vec![Switch::Savage, Switch::Critical, Switch::Orb1]));
    assert_eq!(["one", "two", "three", "average"].map(hits_of), [Some(Hits::Only(0)), Some(Hits::Only(1)), Some(Hits::Only(2)), Some(Hits::Standing)]);
}

// A conjure: or c: in front points a switch at the spirit, spaced or not, two-word names too. Enemies have no spirit.
#[test]
fn conjure_words_switch_the_spirit() {
    let read = versus_of(&["red", "c:weaken", "crit", "conjure:savage", "blow", "c:", "surge"], &known).map(|(_, asked)| asked);

    assert_eq!(read, Ok(Switched { own: vec![Switch::Critical], spirit: vec![Switch::Weaken, Switch::Savage, Switch::Surge], orbs: Vec::new() }));
    assert_eq!(switches_of(&words("c:weaken")), Err(ENEMY_VERSUS_HINT.to_owned()));
}

// An orb: or o: in front names an on/off orb by its effect, spaced or not, wherever it is worn. Enemies wear none.
#[test]
fn orb_words_switch_an_orb_by_name() {
    let read = versus_of(&["red", "o:berserker", "crit", "orb:cash", "back", "o:", "shortened", "cooldown", "o:cost-down", "teacher", "bear"], &known);

    assert_eq!(read.map(|(versus, asked)| (versus.foe.labels().collect::<Vec<_>>(), asked)), Ok((vec![Identity::TraitRed, Identity::TraitWitch], Switched { own: vec![Switch::Critical], spirit: Vec::new(), orbs: vec![BERSERKER, CASH_BACK, COOLDOWN, COST_DOWN] })));
    assert_eq!(versus_of(&["o"], &known).map(|(_, asked)| asked.own), Ok(vec![Switch::Orb1]), "a bare o is still the first slot");
    assert_eq!(switches_of(&words("o:berserker")), Err(ENEMY_VERSUS_HINT.to_owned()));
}

#[test]
fn clip_aliases_and_flags() {
    let read = motion("25 anim c -x webp --cull 40 -c -g -w -o");

    assert_eq!(read.clip, Clip::Spirit);
    assert_eq!(read.format, Some(Format::WebP));
    assert_eq!(read.cull, Some(40));
    assert_eq!(read.overlays, Overlays { combat: true, rig: true, world: true, origin: true });
    assert!(motion("25 a -b -x gif").background);
    assert_eq!((motion("25 a -q 90 -p 40").quality, motion("25 a -q 90 -p 40").compression), (Some(90), Some(40)));
    assert_eq!(motion("25 a --quality 150 --compress -5").quality, Some(100), "clamped like the app's field");
    assert_eq!(motion("25 a -p -5").compression, Some(0));
    assert!(parse("25 a -m 5", Kind::Cat).is_err(), "-m is not a flag");
    assert_eq!(motion("25 -q 50").quality, Some(50), "a quality flag means animation");
    assert_eq!(motion("25 a --background --format GIF").format, Some(Format::Gif));
    assert_eq!([motion("25 -x a").format, motion("25 -x w").format, motion("25 -x G").format], [Some(Format::Avif), Some(Format::WebP), Some(Format::Gif)]);
    assert_eq!(motion("bahamut cat -x a").format, Some(Format::Avif), "the a after -x is the format, not the animation keyword");
    assert_eq!(motion("25 a").clip, Clip::Attack);
    assert_eq!(motion("25 a r").clip, Clip::Surface);
}

// su moved from surface to summon when the entrance clips arrived; surface keeps sf, rise and r.
#[test]
fn entrance_clips_have_their_own_words() {
    assert_eq!([motion("25 summon").clip, motion("25 su").clip, motion("25 a su -x gif").clip], [Clip::Summon; 3]);
    assert_eq!([motion("25 spawn").clip, motion("25 sn").clip, motion("bahamut cat sn -r 0~10").clip], [Clip::Spawn; 3]);
    assert_eq!([motion("25 sf").clip, motion("25 surface").clip], [Clip::Surface; 2]);
    assert_eq!(parse("spawn of doom", Kind::Enemy).map(|request| request.unit), Ok(Unit::Name("spawn of doom".to_owned())), "the word stays in a name");
    assert!(parse("25 su -e", Kind::Cat).is_err(), "only walk and idle loop");
}

// From an audit of every name in every language: "a" is also an ordinary word.
#[test]
fn a_word_that_doubles_as_a_keyword_stays_in_a_name() {
    let name = |text: &str, kind: Kind| parse(text, kind).map(|request| request.unit);

    assert_eq!(name("Cats in a Box", Kind::Cat), Ok(Unit::Name("Cats in a Box".to_owned())));
    assert_eq!(name("A Gift of Cats", Kind::Cat), Ok(Unit::Name("A Gift of Cats".to_owned())));
    assert_eq!(name("Valchiria oscura a cavallo", Kind::Cat), Ok(Unit::Name("Valchiria oscura a cavallo".to_owned())));
    assert_eq!(name("teacher a walk", Kind::Enemy), Ok(Unit::Name("teacher".to_owned())));
    assert_eq!(parse("teacher a walk", Kind::Enemy).map(|request| request.whole), Ok(None));
}

// "Teacher A" is a real enemy, so a trailing "a" keeps both readings for the lookup to settle.
#[test]
fn a_trailing_keyword_keeps_the_whole_name_too() {
    let read = parse("Teacher A", Kind::Enemy).unwrap();

    assert_eq!(read.unit, Unit::Name("Teacher".to_owned()));
    assert_eq!(read.whole.as_deref(), Some("Teacher A"));
}

// The form flag goes anywhere after the unit, for a picture or an animation alike.
#[test]
fn a_form_flag_follows_a_name_or_an_id() {
    let read = |text: &str| parse(text, Kind::Cat).map(|request| (request.unit, request.form));

    assert_eq!(read("bahamut cat -f normal"), Ok((Unit::Name("bahamut cat".to_owned()), Some(0))));
    assert_eq!(read("bahamut cat --form 2"), Ok((Unit::Name("bahamut cat".to_owned()), Some(1))));
    assert_eq!(read("bahamut cat -F s"), Ok((Unit::Name("bahamut cat".to_owned()), Some(2))));
    assert_eq!(read("bahamut cat --form ULTRA"), Ok((Unit::Name("bahamut cat".to_owned()), Some(3))));
    assert_eq!(read("bahamut cat -f e"), Ok((Unit::Name("bahamut cat".to_owned()), Some(1))));
    assert_eq!(read("25 -f 1"), Ok((Unit::Id(25, None), Some(0))));
    assert_eq!(read("25-t"), Ok((Unit::Id(25, Some(2)), None)));
    assert_eq!(read("25_n"), Ok((Unit::Id(25, Some(0)), None)));
    assert_eq!(stats("bahamut cat -f 1 s -l 50").level.as_deref(), Some("50"));
    assert_eq!(motion("bahamut cat -f u a walk").clip, Clip::Walk);
    assert_eq!(read("bahamut cat a walk -f u"), Ok((Unit::Name("bahamut cat".to_owned()), Some(3))));
    assert_eq!(read("bahamut cat t all -f t"), Ok((Unit::Name("bahamut cat".to_owned()), Some(2))));
    assert_eq!(read("bahamut cat form u"), Ok((Unit::Name("bahamut cat form u".to_owned()), None)), "the old word is just a word now");
    assert_eq!(parse("25 -f 9", Kind::Cat).map(|request| request.form), Err(FORM_HINT.to_owned()));
    assert!(parse("25 -f", Kind::Cat).is_err() && parse("25 -fu", Kind::Cat).is_err() && parse("akaza -f 2", Kind::Enemy).is_err());
}

#[test]
fn stats_or_animation_is_worked_out_from_the_options() {
    assert_eq!(motion("25 walk -e").clip, Clip::Walk);
    assert_eq!(motion("25 i").clip, Clip::Idle);
    assert_eq!(motion("25 -r 0~30").range, Some((0, 30)));
    assert_eq!(motion("jamiera cat -c -w").overlays, Overlays { combat: true, world: true, ..Overlays::default() });
    assert_eq!(motion("crazed bahamut cat showcase -x webp").clip, Clip::Showcase);
    assert_eq!(stats("25 -t all").talents, Some(vec![Talent::All]));
    assert_eq!(stats("jamiera cat -l 50+70").level.as_deref(), Some("50+70"));
    assert!(matches!(parse("akaza -m 400%", Kind::Enemy).map(|request| request.want), Ok(Want::Stats(_))));
    assert!(parse("25 -t all -r 0~5", Kind::Cat).is_err());
    assert!(matches!(parse("25 s", Kind::Cat).map(|request| request.want), Ok(Want::Stats(_))));
    assert_eq!(motion("25 a").clip, Clip::Attack);
}

// A clip word inside a name only ends it when real animation options follow.
#[test]
fn a_page_word_opens_its_page() {
    assert_eq!(stats("25 t").page, Page::Talents);
    assert_eq!(stats("25 talents -l 30").page, Page::Talents);
    assert_eq!(stats("25 d").page, Page::Details, "d alone is the details page, not the dig animation");
    assert_eq!(stats("25 details").page, Page::Details);
    assert_eq!(stats("25 s").page, Page::Stats);
    assert_eq!(stats("25 -l 30").page, Page::Stats);
    assert_eq!((stats("25 g").page, stats("25 graph -l 30").page, stats("bahamut cat g").page), (Page::Graph, Page::Graph, Page::Graph));
    assert_eq!((stats("25 g -t 10 5").page, stats("25 g -t 10 5").talents), (Page::Graph, Some(vec![Talent::Level(10), Talent::Level(5)])), "a graph takes the build like stats do");
    assert!(matches!(parse("akaza graph -m 400", Kind::Enemy).map(|request| request.want), Ok(Want::Stats(Stats { page: Page::Graph, .. }))));
    assert_eq!(Page::tagged(Page::Graph.tag()), Some(Page::Graph));
    assert!(matches!(parse("akaza d", Kind::Enemy).map(|request| request.want), Ok(Want::Stats(Stats { page: Page::Details, .. }))));
    assert!(matches!(parse("25 a d", Kind::Cat).map(|request| request.want), Ok(Want::Motion(Motion { clip: Clip::Dig, .. }))));
    assert!(matches!(parse("25 dig", Kind::Cat).map(|request| request.want), Ok(Want::Motion(Motion { clip: Clip::Dig, .. }))));
    assert!(matches!(parse("25 a s", Kind::Cat).map(|request| request.want), Ok(Want::Motion(Motion { clip: Clip::Soul, .. }))));
    assert!(matches!(parse("25 soul", Kind::Cat).map(|request| request.want), Ok(Want::Motion(Motion { clip: Clip::Soul, .. }))));
}

// The flags beat the Buttons setting for one request: -i turns it around, the long ones say outright, the last one wins.
#[test]
fn a_buttons_flag_overrides_the_setting() {
    assert_eq!(stats("25").buttons, None);
    assert_eq!(stats("25 -i").buttons, Some(Toggle::Flip));
    assert_eq!(stats("25 t --interactive -t all").buttons, Some(Toggle::On));
    assert_eq!(stats("25 -i --interactive-off").buttons, Some(Toggle::Off));
    assert!(parse("25 -l 30 -d", Kind::Cat).is_err(), "-d is gone");
    assert!(matches!(parse("akaza -i -m 400%", Kind::Enemy).map(|request| request.want), Ok(Want::Stats(Stats { buttons: Some(Toggle::Flip), magnification: Some((400, 400)), .. }))));
    assert_eq!(parse("bahamut cat -i", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("bahamut cat".to_owned())));
    assert!(parse("25 a walk -i", Kind::Cat).is_err(), "the flags belong to pictures, not animations");
}

// After the page word everything up to a flag is talents, so the cat's own level is always the flag.
#[test]
fn the_talents_page_reads_talents_without_the_flag() {
    assert_eq!(stats("25 t all").talents, Some(vec![Talent::All]));
    assert_eq!(stats("25 t 10 10 5").talents, Some(vec![Talent::Level(10), Talent::Level(10), Talent::Level(5)]));
    assert_eq!(stats("25 talents attack buff 5 none").talents, Some(vec![Talent::Named("attack buff".to_owned(), Some(5)), Talent::None]));

    let leveled = stats("25 t 10 5 -l 30");

    assert_eq!((leveled.level.as_deref(), leveled.talents), (Some("30"), Some(vec![Talent::Level(10), Talent::Level(5)])));
    assert_eq!((stats("25 t 30").level, stats("25 t 30").talents), (None, Some(vec![Talent::Level(30)])), "a plain number is a talent's level here");

    let mixed = stats("25 t 10 -i -t ultra");

    assert_eq!((mixed.buttons, mixed.talents), (Some(Toggle::Flip), Some(vec![Talent::Level(10), Talent::Ultra])));
    assert_eq!(parse("bahamut cat t all", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("bahamut cat".to_owned())));
}

#[test]
fn stages_and_maps_take_a_buttons_flag_too() {
    let read = |text: &str, kind: Kind| parse(text, kind).map(|request| {
        let buttons = request.buttons();

        (request.unit, request.crowns, buttons, request.tail)
    });

    assert_eq!(read("earthshaker -i", Kind::Stage), Ok((Unit::Name("earthshaker".to_owned()), None, Some(Toggle::Flip), "-i".to_owned())));
    assert_eq!(read("earthshaker -c 4 --interactive-off", Kind::Stage), Ok((Unit::Name("earthshaker".to_owned()), Some(4), Some(Toggle::Off), "-c 4 --interactive-off".to_owned())));
    assert_eq!(read("R 1 2 --interactive -c 2", Kind::Stage), Ok((Unit::Code("R001-02".to_owned()), Some(2), Some(Toggle::On), "--interactive -c 2".to_owned())));
    assert_eq!(read("the legend begins -i", Kind::Map).map(|read| read.2), Ok(Some(Toggle::Flip)));
    assert_eq!([Toggle::On, Toggle::Off, Toggle::Flip].map(buttons_flag).map(buttons_of), [Some(Toggle::On), Some(Toggle::Off), Some(Toggle::Flip)], "a map passes the flag on to the stage picked");
    assert_eq!(read("earthshaker", Kind::Stage).map(|read| read.2), Ok(None));
    assert!(read("earthshaker -i nonsense", Kind::Stage).is_err());
    assert!(tune("earthshaker -i").is_err(), "music is not a block");
}

// The plate flag turns the rest of the request into the text to draw, wherever it sits, and nothing after it is a flag.
#[test]
fn a_plate_flag_takes_the_rest_as_text() {
    assert_eq!(plate("--plate Steel Forge Lv.7"), Some("Steel Forge Lv.7".to_owned()));
    assert_eq!(plate("Steel  Forge -P"), Some("Steel Forge".to_owned()));
    assert_eq!(plate("--nameplate Don't Stop! -c 4"), Some("Don't Stop! -c 4".to_owned()));
    assert_eq!(plate("—plate Round 2"), Some("Round 2".to_owned()), "a phone turns two dashes into one long one");
    assert_eq!(plate("-p"), Some(String::new()));
    assert_eq!(plate("earthshaker -c 4"), None);
}

// The page and the flag are two things: one picks what to look at, the other what to apply.
#[test]
fn the_talents_page_and_the_talents_flag_work_apart_and_together() {
    let both = stats("25 t -t all");

    assert_eq!((both.page, both.talents), (Page::Talents, Some(vec![Talent::All])));
    assert_eq!((stats("25 -t all").page, stats("25 -t all").talents), (Page::Stats, Some(vec![Talent::All])));
    assert_eq!((stats("25 d -t 10 5").page, stats("25 d -t 10 5").talents), (Page::Details, Some(vec![Talent::Level(10), Talent::Level(5)])));
    assert_eq!(stats("25 t").talents, None);
}

#[test]
fn a_page_word_only_ends_a_name_when_the_rest_reads() {
    let named = |text: &str, kind: Kind| parse(text, kind).map(|request| (request.unit, request.whole));

    assert_eq!(named("bahamut cat t", Kind::Cat), Ok((Unit::Name("bahamut cat".to_owned()), Some("bahamut cat t".to_owned()))));
    assert_eq!(named("vitamin d cat", Kind::Cat), Ok((Unit::Name("vitamin d cat".to_owned()), None)));
    assert_eq!(named("mr t", Kind::Enemy), Ok((Unit::Name("mr t".to_owned()), None)), "enemies have no talents page, so t is part of the name");
    assert_eq!(named("the details man", Kind::Enemy), Ok((Unit::Name("the details man".to_owned()), None)));
}

#[test]
fn a_clip_word_ends_a_name_only_when_it_carries_on() {
    assert_eq!(parse("jamiera cat walk", Kind::Cat).map(|request| (request.unit, request.whole)), Ok((Unit::Name("jamiera cat".to_owned()), Some("jamiera cat walk".to_owned()))));
    assert_eq!(parse("dig attack cat", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("dig attack cat".to_owned())));
}

// An enemy's magnification goes after its flag like a cat's level, with or without the percent sign.
#[test]
fn a_magnification_goes_after_its_flag() {
    let magnified = |text: &str| parse(text, Kind::Enemy).map(|request| (request.unit, request.want));
    let at = |hitpoints: i32, attack: i32| Want::Stats(Stats { magnification: Some((hitpoints, attack)), ..Stats::default() });

    assert_eq!(magnified("akaza -m 400%"), Ok((Unit::Name("akaza".to_owned()), at(400, 400))));
    assert_eq!(magnified("akaza s --magnification 400"), Ok((Unit::Name("akaza".to_owned()), at(400, 400))));
    assert_eq!(magnified("763 -M 400/200"), Ok((Unit::Id(763, None), at(400, 200))));
    assert_eq!(magnified("akaza -m 400%/200%").map(|(_, want)| want), Ok(at(400, 200)));

    for text in ["763 400", "763 400%", "763 s 400", "763 -m400", "763 -m", "763 -m 0", "akaza -m half"] {
        assert!(parse(text, Kind::Enemy).is_err(), "{text}");
    }

    assert_eq!(magnified("akaza -m x").map(|(_, want)| want), Err(MAGNIFICATION_HINT.to_owned()));
    assert_eq!(magnified("akaza 400%").map(|(unit, _)| unit), Ok(Unit::Name("akaza 400%".to_owned())), "a naked percentage is just a word now");
    assert!(parse("25 -m 400", Kind::Cat).is_err(), "cats go by level");
    assert_eq!(parse("cat 2000", Kind::Cat).map(|request| request.unit), Ok(Unit::Name("cat 2000".to_owned())));
}

#[test]
fn loop_takes_its_settings_and_a_window() {
    assert_eq!(motion("25 a walk -e").looping, Some(Looping::default()));
    assert_eq!(motion("25 a idle --loop min 20 max 200 diff 10").looping, Some(Looping { minimum: 20, maximum: Some(200), difference: 10 }));

    let windowed = motion("25 a w -e min 10 -r 30~120");

    assert_eq!((windowed.looping.map(|held| held.minimum), windowed.range), (Some(10), Some((30, 120))));
    assert!(parse("25 a attack -e", Kind::Cat).is_err());
    assert!(parse("25 a knockback -e", Kind::Cat).is_err());
    assert!(parse("25 a walk -e -r 50~10", Kind::Cat).is_err());
}

// hg!update reads one part and only the flags that part takes, each with its short form.
#[test]
fn an_update_takes_a_part_and_its_own_flags() {
    let one = |text: &str| match update(text) {
        Ok(Update::One(section, tuning)) => (section, tuning),
        other => panic!("{text}: {other:?}"),
    };

    assert_eq!(one("cats"), (Section::Cats, Tuning::default()));
    assert_eq!(one("c -f true -l max -p details"), (Section::Cats, Tuning { form: Some(2), level: Some("max".to_owned()), page: Some(Page::Details), ..Tuning::default() }));
    assert_eq!(one("forms --talents none --level 50+70 --page abilities"), (Section::Forms, Tuning { talents: Some(Gift::None), level: Some("50+70".to_owned()), page: Some(Page::Stats), ..Tuning::default() }));
    assert_eq!(one("t -p a"), (Section::Talents, Tuning { page: Some(Page::Stats), ..Tuning::default() }));
    assert_eq!(one("enemies -m max -p description"), (Section::Enemies, Tuning { magnification: Some(Strength::Peak), page: Some(Page::Details), ..Tuning::default() }));
    assert_eq!(one("e --magnification 400%/200%").1.magnification, Some(Strength::Pair(400, 200)));
    assert_eq!([one("story").1.crown, one("s -c").1.crown, one("s --crown 4").1.crown, one("S -C 1").1.crown], [None, Some(Crown::Newest), Some(Crown::Set(4)), Some(Crown::Set(1))]);
    assert_eq!((update("all"), update("A")), (Ok(Update::Every(None)), Ok(Update::Every(None))));
    assert_eq!((update("all -r jp"), update("a --region global")), (Ok(Update::Every(Some(Line::Japan))), Ok(Update::Every(Some(Line::Global)))));
    assert_eq!([one("c -r japan").1.region, one("e -p d --region en").1.region, one("s -c -r TW").1.region, one("f").1.region], [Some(Line::Japan), Some(Line::Global), Some(Line::Global), None]);

    for text in ["", "dogs", "all -l 50", "all -r", "cats -r mars", "all -r jp -p d", "cats -t all", "forms -f 3", "talents -m 400", "enemies -l 50", "enemies -p talents", "story -p details", "story -c 5", "story -c 0", "cats -l", "cats -p", "cats 50", "cats -f -l 50"] {
        assert!(update(text).is_err(), "{text}");
    }
}

#[test]
fn a_level_and_a_magnification_can_be_the_most_there_is() {
    assert_eq!(stats("25 -l max").level.as_deref(), Some("max"));
    assert_eq!(stats("25 -L MAX").level.as_deref(), Some("max"));

    let peak = |text: &str| parse(text, Kind::Enemy).map(|request| match request.want {
        Want::Stats(stats) => (stats.peak, stats.magnification),
        Want::Motion(_) => (false, None),
    });

    assert_eq!(peak("akaza -m max"), Ok((true, None)));
    assert_eq!(peak("akaza -m 400"), Ok((false, Some((400, 400)))));
    assert!(parse("akaza -m most", Kind::Enemy).is_err());
}
