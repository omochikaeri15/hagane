use std::sync::Arc;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use tracing::warn;

use foundry::common::keys::sanitize;
use foundry::domains::mods::{NOTICE, NOTICE_TITLE};
use foundry::domains::sandbox::purpose;
use foundry::domains::settings::{RegionKey, UserKeys};

use crate::platform::Platform;
use crate::widget::{Popup, drawer};

const KEYS_KEY: &str = "keys";
const KEYS_FILE: &str = "keys.json";
const KEYS_ACCEPT: &str = ".json";
const KEYS_MIME: &str = "application/json";
const KEYS_LIMIT: u64 = 1024 * 1024;
const NOTICE_WIDTH: f32 = 460.0;
const KEYS_WIDTH: f32 = 650.0;
const KEYS_NARROW_WIDTH: f32 = 380.0;
const ENDED_MS: u32 = 2000;
const CONFIRM_MS: u32 = 2000;
const VALID_FILL: &str = "background: #1e5028;";
const INVALID_FILL: &str = "background: #781e1e;";
const REGIONS: [&str; 4] = ["Japan", "Global", "Taiwan", "Korea"];
const KEYS_TITLE: &str = "Manage Decryption Keys";
const LOAD_LABEL: &str = "Load Keys";
const LOADED_LABEL: &str = "Loaded!";
const EXPORT_LABEL: &str = "Export Keys";
const EXPORTED_LABEL: &str = "Exported!";
const FAILED_LABEL: &str = "Failed!";
const VALIDATE_LABEL: &str = "Validate Keys";
const DELETE_LABEL: &str = "Delete Keys";
const CONFIRM_LABEL: &str = "Are You Sure?";
const REGION_HEAD: &str = "Region";
const KEY_HEAD: &str = "Decryption Key";
const IV_HEAD: &str = "Initialization Vector";
const KEY_HINT: &str = "Key";
const IV_HINT: &str = "IV";

#[derive(Clone, Copy)]
pub(crate) struct Lock {
    keys: Signal<UserKeys>,
    proven: Signal<bool>,
    noticed: Signal<bool>,
}

pub(crate) fn provide(platform: &Platform) -> Lock {
    let held = platform.host().recall(KEYS_KEY).and_then(|json| serde_json::from_str::<UserKeys>(&json).ok()).unwrap_or_default();
    let proven = held.proven();

    use_context_provider(|| Lock { keys: Signal::new(held), proven: Signal::new(proven), noticed: Signal::new(false) })
}

pub(crate) fn lock() -> Lock {
    use_context::<Lock>()
}

impl Lock {
    pub(crate) fn barred(self) -> bool {
        !*self.proven.peek()
    }

    pub(crate) fn refused(self) -> bool {
        let mut noticed = self.noticed;
        let barred = self.barred();

        if barred {
            noticed.set(true);
        }

        barred
    }

    fn keep(self, platform: &Platform, keys: UserKeys) {
        let (mut held, mut proven) = (self.keys, self.proven);

        if let Ok(json) = serde_json::to_string(&keys) {
            platform.host().remember(KEYS_KEY, &json);
        }

        proven.set(keys.proven());
        held.set(keys);
    }
}

fn region(keys: &mut UserKeys, index: usize) -> &mut RegionKey {
    match index {
        0 => &mut keys.ja,
        1 => &mut keys.en,
        2 => &mut keys.tw,
        _ => &mut keys.ko,
    }
}

fn blank(keys: &UserKeys) -> bool {
    regions(keys).iter().all(|held| held.key.is_empty() && held.iv.is_empty())
}

fn regions(keys: &UserKeys) -> [&RegionKey; 4] {
    [&keys.ja, &keys.en, &keys.tw, &keys.ko]
}

fn flash<T: Copy + 'static>(platform: &Platform, mut slot: Signal<Option<T>>, mut round: Signal<u32>, shown: T, millis: u32) {
    let next = *round.peek() + 1;
    let sleeper = platform.clone();

    round.set(next);
    slot.set(Some(shown));

    spawn_forever(async move {
        sleeper.host().sleep(millis).await;

        if *round.peek() == next {
            slot.set(None);
        }
    });
}

fn feedback(held: Option<bool>, resting: &'static str, done: &'static str) -> (&'static str, &'static str) {
    match held {
        Some(true) => (done, "btn btn-status-success btn-popup-action"),
        Some(false) => (FAILED_LABEL, "btn btn-status-danger btn-popup-action"),
        None => (resting, "btn btn-primary btn-popup-action"),
    }
}

fn fill(checked: Option<bool>) -> &'static str {
    match checked {
        Some(true) => VALID_FILL,
        Some(false) => INVALID_FILL,
        None => "",
    }
}

#[component]
pub(crate) fn Notice() -> Element {
    let mut open = lock().noticed;

    rsx! {
        Popup { title: NOTICE_TITLE, open, width: NOTICE_WIDTH, modal: true, class: "lock-notice",
            div { class: "lock-notice-body",
                div { class: "lock-notice-text", "{NOTICE}" }
                button { class: "btn btn-success btn-popup-action", onclick: move |_| open.set(false), "{purpose::OKAY}" }
            }
        }
    }
}

#[component]
pub(crate) fn ManageKeys(open: Signal<bool>) -> Element {
    let platform = use_context::<Platform>();
    let lock = lock();
    let narrow = (drawer::drawers().narrow)();
    let mut checked: Signal<Option<[(bool, bool); 4]>> = use_signal(|| None);
    let loaded: Signal<Option<bool>> = use_signal(|| None);
    let load_round = use_signal(|| 0u32);
    let exported: Signal<Option<bool>> = use_signal(|| None);
    let export_round = use_signal(|| 0u32);
    let confirming: Signal<Option<()>> = use_signal(|| None);
    let confirm_round = use_signal(|| 0u32);
    let keys = (lock.keys)();
    let validations = checked();
    let (load_label, load_class) = feedback(loaded(), LOAD_LABEL, LOADED_LABEL);
    let (export_label, export_class) = feedback(exported(), EXPORT_LABEL, EXPORTED_LABEL);
    let delete_label = if confirming().is_some() { CONFIRM_LABEL } else { DELETE_LABEL };
    let (key_hint, iv_hint) = if narrow { (KEY_HEAD, IV_HEAD) } else { (KEY_HINT, IV_HINT) };
    let loader = platform.clone();
    let exporter = platform.clone();
    let deleter = platform.clone();

    use_effect(move || {
        if !open() {
            checked.set(None);
        }
    });

    rsx! {
        Popup { title: KEYS_TITLE, open, width: if narrow { KEYS_NARROW_WIDTH } else { KEYS_WIDTH }, class: "keys-popup",
            div { class: "keys-body",
                div { class: "keys-actions",
                    button {
                        class: "{load_class}",
                        onclick: move |_| {
                            let platform = loader.clone();
                            let picking = platform.host().pick_file(KEYS_ACCEPT, KEYS_LIMIT);

                            spawn_forever(async move {
                                let picked = match picking.await {
                                    Ok(Some(picked)) => picked,
                                    Ok(None) => return,
                                    Err(fault) => {
                                        warn!("A settings file could not be read: {fault}");
                                        flash(&platform, loaded, load_round, false, ENDED_MS);

                                        return;
                                    }
                                };
                                let parsed = picked.bytes.and_then(|bytes| serde_json::from_slice::<UserKeys>(&bytes).ok()).map(|mut parsed| {
                                    for index in 0..REGIONS.len() {
                                        let held = region(&mut parsed, index);

                                        held.key = sanitize(&held.key);
                                        held.iv = sanitize(&held.iv);
                                    }

                                    parsed
                                });
                                let parsed = parsed.filter(|held| !blank(held));
                                let landed = parsed.is_some();

                                if let Some(parsed) = parsed {
                                    checked.set(None);
                                    lock.keep(&platform, parsed);
                                }

                                flash(&platform, loaded, load_round, landed, ENDED_MS);
                            });
                        },
                        "{load_label}"
                    }
                    button {
                        class: "{export_class}",
                        onclick: move |_| {
                            let written = serde_json::to_string_pretty(&*lock.keys.peek()).ok();
                            let landed = written.is_some();

                            if let Some(json) = written {
                                exporter.host().download(KEYS_FILE, KEYS_MIME, Arc::from(json.into_bytes()));
                            }

                            flash(&exporter, exported, export_round, landed, ENDED_MS);
                        },
                        "{export_label}"
                    }
                    button { class: "btn btn-primary btn-popup-action", onclick: move |_| checked.set(Some(lock.keys.peek().validate())), "{VALIDATE_LABEL}" }
                    button {
                        class: "btn btn-danger btn-popup-action",
                        disabled: blank(&keys),
                        onclick: move |_| {
                            if confirming.peek().is_none() {
                                flash(&deleter, confirming, confirm_round, (), CONFIRM_MS);

                                return;
                            }

                            let (mut confirming, mut round) = (confirming, confirm_round);
                            let next = *round.peek() + 1;

                            round.set(next);
                            confirming.set(None);
                            checked.set(None);
                            lock.keep(&deleter, UserKeys::default());
                        },
                        "{delete_label}"
                    }
                }
                div { class: "keys-table",
                    div { class: "keys-head zebra-header",
                        span { class: "keys-region", "{REGION_HEAD}" }
                        span { class: "keys-cell", "{KEY_HEAD}" }
                        span { class: "keys-cell", "{IV_HEAD}" }
                    }
                    for (index, (label, held)) in REGIONS.into_iter().zip(regions(&keys)).enumerate() {
                        div { key: "{label}", class: if index % 2 == 0 { "keys-row zebra-row-even" } else { "keys-row zebra-row-odd" },
                            span { class: "keys-region", "{label}" }
                            input {
                                class: "input keys-cell",
                                r#type: "text",
                                autocomplete: "off",
                                spellcheck: "false",
                                placeholder: "{key_hint}",
                                style: fill(validations.map(|held| held[index].0)),
                                value: "{held.key}",
                                oninput: {
                                    let platform = platform.clone();

                                    move |event: FormEvent| {
                                        let mut next = lock.keys.peek().clone();

                                        region(&mut next, index).key = sanitize(&event.value());
                                        checked.set(None);
                                        lock.keep(&platform, next);
                                    }
                                },
                            }
                            input {
                                class: "input keys-cell",
                                r#type: "text",
                                autocomplete: "off",
                                spellcheck: "false",
                                placeholder: "{iv_hint}",
                                style: fill(validations.map(|held| held[index].1)),
                                value: "{held.iv}",
                                oninput: {
                                    let platform = platform.clone();

                                    move |event: FormEvent| {
                                        let mut next = lock.keys.peek().clone();

                                        region(&mut next, index).iv = sanitize(&event.value());
                                        checked.set(None);
                                        lock.keep(&platform, next);
                                    }
                                },
                            }
                        }
                    }
                }
            }
        }
    }
}
