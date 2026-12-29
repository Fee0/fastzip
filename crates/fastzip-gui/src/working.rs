use std::time::{Duration, Instant};

use fastzip_core::{CancelToken, bytes_per_second, format_size};
use iced::Task;
use icedcn::theme::text::Muted;
use icedcn::theme::{Bg, Fg};
use icedcn::widget::text::Ellipsis;
use icedcn::widget::{button, column, container, progress, row, text};
use icedcn::{Center, Fill, View};

use crate::icon::Icon;
use crate::job::{self, Sample, Update};
use crate::operation::{Ending, Operation};
use crate::ui::{self, Page};

const SHORTEST_TIME_FOR_ESTIMATES: Duration = Duration::from_millis(500);

#[derive(Clone, Debug)]
pub enum Message {
    Updated(Update<Ending>),
    Cancel,
}

pub struct State {
    title: String,
    icon: Icon,
    sample: Sample,
    started: Instant,
    elapsed: Duration,
    cancel: CancelToken,
}

impl State {
    pub fn start(operation: Operation) -> (Self, Task<Message>) {
        let state = Self::of(&operation);
        let cancel = state.cancel.clone();
        let task = job::run_monitored(move |monitor| operation.perform(monitor, &cancel));
        (state, task.map(Message::Updated))
    }

    fn of(operation: &Operation) -> Self {
        let name = ui::file_name(operation.subject());
        let (verb, icon) = match operation {
            Operation::Extract(..) => ("Extracting", Icon::FolderOpen),
            Operation::Test(_) => ("Checking", Icon::Search),
            Operation::Compress(_) => ("Creating", Icon::Archive),
        };
        Self {
            title: format!("{verb} {name}"),
            icon,
            sample: Sample::default(),
            started: Instant::now(),
            elapsed: Duration::ZERO,
            cancel: CancelToken::new(),
        }
    }

    pub fn update(&mut self, message: Message) -> Option<Ending> {
        match message {
            Message::Updated(Update::Sampled(sample)) => {
                if self.sample.total_bytes.is_none() && sample.total_bytes.is_some() {
                    self.started = Instant::now();
                }
                self.sample = sample;
                self.elapsed = self.started.elapsed();
                None
            }
            Message::Updated(Update::Finished(ending)) => Some(ending),
            Message::Cancel => {
                self.cancel();
                None
            }
        }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    fn percent(&self) -> Option<f32> {
        let total = self.sample.total_bytes?;
        let done = self.sample.done_bytes.min(total);
        Some((done as f64 * 100.0 / total.max(1) as f64) as f32)
    }

    pub fn window_title(&self) -> String {
        match self.percent() {
            Some(percent) => format!("{percent:.0} % {}", self.title),
            None => self.title.clone(),
        }
    }

    fn speed_and_time_left(&self) -> (String, String) {
        let unknown = || "\u{2013}".to_owned();
        let Some(total) = self.sample.total_bytes else {
            return (unknown(), unknown());
        };
        let done = self.sample.done_bytes;
        if done == 0 || self.elapsed < SHORTEST_TIME_FOR_ESTIMATES {
            return (unknown(), unknown());
        }
        let speed = bytes_per_second(done, self.elapsed).max(1);
        let seconds_left = total.saturating_sub(done).div_ceil(speed);
        (
            format!("{}/s", format_size(speed)),
            ui::duration(Duration::from_secs(seconds_left)),
        )
    }

    pub fn view(&self, page: Page) -> View<'_, Message> {
        let is_cancelling = self.cancel.is_cancelled();
        let (speed, time_left) = self.speed_and_time_left();
        let status = match (is_cancelling, self.percent()) {
            (true, _) => "Cancelling\u{2026}".to_owned(),
            (false, None) => "Preparing\u{2026}".to_owned(),
            (false, Some(percent)) => format!("{percent:.0} %"),
        };
        let done = match self.sample.total_bytes {
            Some(total) => format!(
                "{} of {}",
                format_size(self.sample.done_bytes.min(total)),
                format_size(total)
            ),
            None => "\u{2013}".to_owned(),
        };
        let cancel = button("Cancel")
            .style(button::Outline)
            .disabled(is_cancelling)
            .on_press(Message::Cancel);
        let content = column![
            row![
                ui::icon_tile(self.icon, Bg::Primary, Fg::PrimaryForeground),
                column![
                    ui::one_line(&self.title, Ellipsis::Middle).semibold(),
                    text(status).style(Muted),
                ]
                .spacing(2)
                .width(Fill),
            ]
            .spacing(12)
            .align_y(Center)
            .width(Fill),
            column![
                progress(self.percent().unwrap_or_default()).width(Fill),
                ui::one_line(&self.sample.entry, Ellipsis::Middle)
                    .size(text::size::XS)
                    .style(Muted),
            ]
            .spacing(8)
            .width(Fill),
            ui::facts([("Done", done), ("Speed", speed), ("Time left", time_left),]),
            container(cancel).width(Fill).align_x(icedcn::Right),
        ]
        .spacing(20)
        .width(Fill);
        ui::centered_card(content.into(), page)
    }
}
