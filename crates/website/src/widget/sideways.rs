use dioxus::prelude::*;

const EDGE: f64 = 1.0;

#[component]
pub(crate) fn Sideways(class: String, #[props(default)] stamp: String, children: Element) -> Element {
    let mut seat: Signal<Option<MountedEvent>> = use_signal(|| None);
    let mut walls = use_signal(|| (true, true));
    let measure = move || {
        let Some(held) = seat.peek().clone() else {
            return;
        };

        spawn(async move {
            let (Ok(offset), Ok(inner), Ok(outer)) = (held.get_scroll_offset().await, held.get_scroll_size().await, held.get_client_rect().await) else {
                return;
            };
            let found = (offset.x <= EDGE, offset.x + outer.size.width >= inner.width - EDGE);

            if *walls.peek() != found {
                walls.set(found);
            }
        });
    };

    use_effect(use_reactive!(|stamp| {
        let _ = stamp;

        measure();
    }));

    let (left, right) = walls();
    let walled = match (left, right) {
        (true, true) => "at-left at-right",
        (true, false) => "at-left",
        (false, true) => "at-right",
        (false, false) => "",
    };

    rsx! {
        div {
            class: "{class} {walled}",
            onmounted: move |event| {
                seat.set(Some(event));
                measure();
            },
            onscroll: move |_| measure(),
            onresize: move |_| measure(),
            {children}
        }
    }
}
