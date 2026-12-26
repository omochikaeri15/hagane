use iced::alignment::Horizontal;
use iced::widget::{button, column, container, markdown, row, scrollable, text, Space};
use iced::{Alignment, Element, Length, Size, Theme};
use tracing::warn;

use foundry::common::notice::{self, Front, Notice, ACKNOWLEDGE_LABEL, NOTE};
use foundry::Vfs;

use crate::common::fonts;
use crate::systems::host::Audition;
use crate::widget::{popup, smooth_scroll};

use super::Message;

const POPUP: popup::Spec = popup::Spec::new(popup::Kind::Notice, Size::new(500.0, 400.0));
const SCROLLBAR_GAP: f32 = 8.0;
const NOTE_SIZE: f32 = 16.0;
const PARAGRAPH_BREAK: &str = "\n\n";
const HELD: Notice = notice::on(Front::Desktop);

#[derive(Default)]
pub(super) struct Music {
    audition: Audition,
    playing: bool,
    available: bool,
}

impl Music {
    pub(super) fn survey(&mut self, vfs: &Vfs) {
        self.available = HELD.track.is_some_and(|track| vfs.locate(track).is_some());
    }

    pub(super) fn toggle(&mut self, vfs: &Vfs) {
        if self.playing {
            return self.stop();
        }

        let Some(track) = HELD.track else {
            return;
        };
        let started = vfs
            .locate(track)
            .and_then(|path| vfs.read(&path).inspect_err(|err| warn!(path = %path.display(), "Notice track could not be read: {}", err)).ok())
            .is_some_and(|bytes| self.audition.play(track, bytes.to_vec(), true));

        if !started {
            warn!("Notice track {track} could not be played");
        }

        self.playing = started;
        self.available = started;
    }

    pub(super) fn stop(&mut self) {
        self.audition.stop();
        self.playing = false;
    }
}

pub(super) fn parse_content() -> Vec<markdown::Item> {
    crate::common::markdown::parse(&HELD.paragraphs().collect::<Vec<_>>().join(PARAGRAPH_BREAK))
}

pub(super) fn hash() -> String {
    HELD.hash()
}

pub(super) fn should_show(acknowledged: &[String]) -> bool {
    HELD.due(notice::today(), acknowledged)
}

pub(super) fn update(state: &mut popup::State, message: popup::Message) -> bool {
    state.update(message, POPUP)
}

fn music_button<'a>(music: &Music) -> Element<'a, Message> {
    let playing = music.playing;
    let glyph = super::theme::centered_text(NOTE)
        .font(fonts::MISC_SYMBOLS)
        .size(NOTE_SIZE)
        .line_height(fonts::MISC_SYMBOLS_LINE_HEIGHT);

    button(glyph)
        .width(Length::Fixed(super::theme::OVERLAY_BUTTON_SIZE))
        .height(Length::Fixed(super::theme::OVERLAY_BUTTON_SIZE))
        .padding(0)
        .on_press_maybe((music.available || playing).then_some(Message::NoticeMusic))
        .style(move |theme: &Theme, status| match playing {
            true => super::theme::success_button(theme, status),
            false => super::theme::primary_button(theme, status),
        })
        .into()
}

pub(super) fn view<'a>(state: &'a popup::State, window: Size, theme: Theme, items: &'a [markdown::Item], music: &'a Music) -> Element<'a, Message> {
    state.view(HELD.title, POPUP, window, Message::Notice, move || {
        let acknowledge = container(
            button(text(ACKNOWLEDGE_LABEL).size(16.0))
                .style(button::primary)
                .on_press(Message::AcknowledgeNotice),
        )
            .width(Length::Fill)
            .align_x(Horizontal::Center);
        let side = super::theme::OVERLAY_BUTTON_SIZE;
        let footer: Element<'a, Message> = match HELD.track {
            Some(_) => row![Space::new().width(side), acknowledge, music_button(music)].align_y(Alignment::End).into(),
            None => acknowledge.into(),
        };

        column![
            smooth_scroll(
                scrollable(
                    markdown::view(items, markdown::Settings::with_text_size(14.0, super::theme::markdown_style(&theme)))
                        .map(Message::OpenUrl)
                )
                    .height(Length::Fill)
                    .spacing(SCROLLBAR_GAP)
            ),
            Space::new().height(20.0),
            footer,
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(20.0)
        .into()
    }, None)
}
