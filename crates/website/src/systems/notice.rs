use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus::prelude::*;
use tracing::warn;

use foundry::common::notice::{self, ACKNOWLEDGE_LABEL, Front, NOTE, spans};

use crate::platform::Platform;
use crate::widget::Popup;

const TRACK_KIND: &str = "audio/ogg";
const ACKNOWLEDGED_KEY: &str = "acknowledged";
const WIDTH: f32 = 500.0;
const BUSY_LABEL: &str = "...";
const HELD: notice::Notice = notice::on(Front::Website);

fn acknowledged(platform: &Platform) -> Vec<String> {
    platform.host().recall(ACKNOWLEDGED_KEY).and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

#[derive(Clone, PartialEq)]
enum Tune {
    Silent,
    Fetching,
    Playing(Rc<str>),
    Failed,
}

impl Tune {
    fn barred(&self) -> bool {
        matches!(self, Self::Fetching | Self::Failed)
    }
}

#[component]
pub(crate) fn Notice() -> Element {
    let platform = use_context::<Platform>();
    let shown = platform.clone();
    let mut open = use_signal(move || HELD.due(shown.host().today(), &acknowledged(&shown)));
    let mut tune = use_signal(|| Tune::Silent);
    let keeper = platform.clone();

    use_effect(move || {
        if !open() && matches!(*tune.peek(), Tune::Fetching | Tune::Playing(_)) {
            tune.set(Tune::Silent);
        }
    });

    let held = tune();
    let music_class = match held {
        Tune::Silent | Tune::Failed => "btn btn-primary notice-music symbols",
        Tune::Fetching => "btn btn-primary notice-music",
        Tune::Playing(_) => "btn btn-success notice-music symbols",
    };
    let music_label = if held == Tune::Fetching { BUSY_LABEL } else { NOTE };

    rsx! {
        Popup { title: HELD.title, open, width: WIDTH, roaming: true, class: "notice-popup",
            div { class: "notice-body",
                div { class: "notice-text scroll",
                    for (at, line) in HELD.paragraphs().enumerate() {
                        p { key: "{at}",
                            for (index, (strong, words)) in spans(line).into_iter().enumerate() {
                                if strong {
                                    b { key: "{index}", "{words}" }
                                } else {
                                    span { key: "{index}", "{words}" }
                                }
                            }
                        }
                    }
                }
                div { class: "notice-actions",
                    button {
                        class: "btn btn-primary btn-popup-action",
                        onclick: move |_| {
                            let mut seen = acknowledged(&keeper);
                            let mine = HELD.hash();

                            if !seen.contains(&mine) {
                                seen.push(mine);
                            }

                            if let Ok(json) = serde_json::to_string(&seen) {
                                keeper.host().remember(ACKNOWLEDGED_KEY, &json);
                            }

                            open.set(false);
                        },
                        "{ACKNOWLEDGE_LABEL}"
                    }
                    if let Some(track) = HELD.track {
                        button {
                            class: "{music_class}",
                            disabled: held.barred(),
                            onclick: move |_| {
                                if *tune.peek() != Tune::Silent {
                                    return tune.set(Tune::Silent);
                                }

                                let fetching = platform.host().fetch(vec![Box::from(track)], Box::new(|_| {}));

                                tune.set(Tune::Fetching);
                                spawn(async move {
                                    let found = fetching.await.inspect_err(|fault| warn!("The notice's track could not be fetched: {fault}")).ok().and_then(|files| files.into_iter().next());

                                    if *tune.peek() != Tune::Fetching || !*open.peek() {
                                        return;
                                    }

                                    tune.set(found.map_or(Tune::Failed, |(_, bytes)| Tune::Playing(Rc::from(format!("data:{TRACK_KIND};base64,{}", STANDARD.encode(&bytes))))));
                                });
                            },
                            "{music_label}"
                        }
                    }
                }
                if let Tune::Playing(source) = held {
                    audio { autoplay: true, r#loop: true, src: "{source}" }
                }
            }
        }
    }
}
