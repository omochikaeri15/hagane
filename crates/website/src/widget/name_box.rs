use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;

use foundry::common::layout::fit::{self, Shape};
use foundry::common::layout;
use foundry::common::layout::ruler::LEAD;

use crate::systems::turn;
use crate::theme::px;

const SMALLEST: f32 = px(layout::NAME_SMALLEST);
const SLACK: f32 = 0.5;

pub(crate) const HEADER: (f32, f32, f32) = (px(layout::NAME_WIDTH), px(layout::NAME_HEIGHT), px(layout::NAME_WRAP));

fn candidates() -> impl Iterator<Item = f32> {
    fit::sizes().map(px)
}

fn fits(size: f32, width: f32, height: f32, allowed: f32, wrap_width: f32) -> bool {
    Shape { lines: (height / (size * LEAD)).round(), width, split: false }.fits(allowed, wrap_width + SLACK)
}

#[component]
pub(crate) fn NameBox(name: String, width: f32, height: f32, wrap_width: f32) -> Element {
    let turn = turn::turn();
    let mut size: Signal<Option<f32>> = use_signal(|| None);
    let mut seen = use_signal(String::new);
    let mut fitted_for = use_signal(|| wrap_width);
    let probes: Rc<RefCell<Vec<(f32, MountedEvent)>>> = use_hook(|| Rc::new(RefCell::new(Vec::new())));
    let mut probed = use_signal(|| 0usize);

    if *seen.peek() != name || *fitted_for.peek() != wrap_width {
        seen.set(name.clone());
        fitted_for.set(wrap_width);
        size.set(None);
        probes.borrow_mut().clear();
    }

    let total = candidates().count();
    let gathered = Rc::clone(&probes);

    use_effect(move || {
        if probed() < total || size.peek().is_some() {
            return;
        }

        let allowed = fit::allowed(&seen.peek());
        let wrap_width = *fitted_for.peek();
        let held: Vec<(f32, MountedEvent)> = gathered.borrow().clone();

        spawn(async move {
            let mut chosen = SMALLEST;

            for (candidate, probe) in held {
                let area = probe.get_client_rect().await.ok().map(|rect| turn.area(rect.origin.x, rect.origin.y, rect.size.width, rect.size.height));

                if area.is_some_and(|area| fits(candidate, area.width as f32, area.height as f32, allowed, wrap_width)) {
                    chosen = candidate;
                    break;
                }
            }

            size.set(Some(chosen));
        });
    });

    let settled = size();
    let shown = settled.unwrap_or(SMALLEST);
    let visibility = if settled.is_some() { "visible" } else { "hidden" };

    rsx! {
        div { class: "name-box", style: "width: {width}px; height: {height}px;",
            span { class: "name-text", style: "max-width: {wrap_width}px; font-size: {shown}px; visibility: {visibility};", "{name}" }
            if settled.is_none() {
                for candidate in candidates() {
                    span {
                        key: "{candidate}",
                        class: "name-probe",
                        style: "max-width: {wrap_width}px; font-size: {candidate}px;",
                        onmounted: {
                            let probes = Rc::clone(&probes);

                            move |event: MountedEvent| {
                                probes.borrow_mut().push((candidate, event));
                                probed.set(probes.borrow().len());
                            }
                        },
                        "{name}"
                    }
                }
            }
        }
    }
}
