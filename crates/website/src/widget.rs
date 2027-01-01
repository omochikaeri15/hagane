mod badge;
mod console;
pub(crate) mod drawer;
mod fit_column;
mod fit_width;
mod hold;
mod name_box;
pub(crate) mod popup;
mod range_row;
mod row_list;
mod settled;
mod sideways;
mod slider;
mod stat_grid;
mod status;
mod superscript;
pub(crate) mod tip;
mod toggle;

use dioxus::prelude::*;

pub(crate) const LOADING: &str = "Loading...";

pub(crate) fn lasting<T: 'static>(first: impl FnOnce() -> T) -> Signal<T> {
    use_hook(|| Signal::new_in_scope(first(), ScopeId::ROOT))
}

pub(crate) use badge::{HeaderCell, SplitBadge};
pub(crate) use console::Console;
pub(crate) use drawer::Drawer;
pub(crate) use fit_column::FitColumn;
pub(crate) use fit_width::{FitWidth, Fitted};
pub(crate) use hold::{Hold, Live};
pub(crate) use name_box::{HEADER, NameBox};
pub(crate) use popup::Popup;
pub(crate) use range_row::{RangeRow, RuleRow, rule_style};
pub(crate) use row_list::RowList;
pub(crate) use settled::Settled;
pub(crate) use sideways::Sideways;
pub(crate) use slider::Slider;
pub(crate) use stat_grid::{StatFrames, StatHeader, StatValue, span};
pub(crate) use status::{HALTED, Halted, Status};
pub(crate) use superscript::{Peers, Superscript, peers};
pub(crate) use tip::Tip;
pub(crate) use toggle::Toggle;

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::pin;
    use std::task::Context;

    use dioxus::core::{spawn_forever, NoOpMutations};
    use dioxus::prelude::*;
    use futures_channel::oneshot;
    use futures_util::task::noop_waker;

    thread_local! {
        static GATE: RefCell<Option<oneshot::Receiver<()>>> = const { RefCell::new(None) };
        static SHOWN: RefCell<Option<Signal<bool>>> = const { RefCell::new(None) };
        static SEEN: RefCell<Option<u32>> = const { RefCell::new(None) };
    }

    #[component]
    fn Page() -> Element {
        let round = super::lasting(|| 7u32);

        use_hook(move || {
            let gate = GATE.with(|gate| gate.borrow_mut().take());

            spawn_forever(async move {
                if let Some(gate) = gate {
                    let _ = gate.await;
                }

                SEEN.with(|seen| *seen.borrow_mut() = Some(*round.peek()));
            });
        });

        rsx! { div {} }
    }

    fn app() -> Element {
        let shown = use_signal(|| true);

        SHOWN.with(|held| *held.borrow_mut() = Some(shown));

        rsx! {
            if shown() {
                Page {}
            }
        }
    }

    // A two second flash started on the Settings page fired after the page was left, read a
    // signal the page had owned, and took the whole site down. State a task that outlives
    // its page still reads has to outlive the page too.
    #[test]
    fn a_task_that_outlives_its_page_still_reads_lasting_state() {
        let (open, gate) = oneshot::channel();

        GATE.with(|held| *held.borrow_mut() = Some(gate));

        let mut dom = VirtualDom::new(app);
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);
        let mut turn = |dom: &mut VirtualDom| {
            for _ in 0..8 {
                {
                    let mut work = pin!(dom.wait_for_work());
                    let _ = work.as_mut().poll(&mut cx);
                }

                dom.render_immediate(&mut NoOpMutations);
            }
        };

        dom.rebuild_in_place();
        turn(&mut dom);

        let mut shown = SHOWN.with(|held| held.borrow().unwrap());

        dom.in_runtime(|| shown.set(false));
        turn(&mut dom);

        open.send(()).unwrap();
        turn(&mut dom);

        assert_eq!(SEEN.with(|seen| *seen.borrow()), Some(7), "the task ran after the page was gone and read its state");
    }
}
