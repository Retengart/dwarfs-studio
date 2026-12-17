use super::{
    App, Edit, Msg,
    labels::{self, Label},
};
use crate::locale::Key;
use crate::locale::Language;
use crate::state::{Field, Page, Status};
use cosmic::{
    Element,
    iced::{self, Alignment, Font, Length::Fill},
    theme,
    widget::{self as w, button as b, icon, space, text},
};
use std::borrow::Cow;

impl App {
    pub(super) fn preferences(&self) -> Vec<Element<'_, Msg>> {
        let l = self.state.language;
        let dark = theme::is_dark();
        let (symbol, tooltip) = if dark {
            ("weather-clear-symbolic", l.text(Key::ThemeLight))
        } else {
            ("weather-clear-night-symbolic", l.text(Key::ThemeDark))
        };
        vec![
            w::dropdown(
                labels::NAMES.as_slice(),
                Language::ALL.iter().position(|x| *x == l),
                Msg::Language,
            )
            .into(),
            b::icon(icon::from_name(symbol))
                .tooltip(tooltip)
                .on_press(Msg::Theme)
                .into(),
        ]
    }
    pub(super) fn confirmation(&self, edit: Edit) -> Element<'_, Msg> {
        let s = &self.state;
        let l = s.language;
        let title = if edit == Edit::Set {
            l.text(Key::ConfirmWrite)
        } else {
            l.text(Key::ConfirmDelete)
        };
        w::dialog()
            .title(title)
            .body(format!(
                "{}\n{}",
                s.field(Field::LocalPath),
                s.field(Field::Attribute)
            ))
            .primary_action(b::destructive(l.text(Key::Confirm)).on_press(Msg::Apply))
            .secondary_action(b::standard(l.text(Key::Cancel)).on_press(Msg::Dismiss))
            .into()
    }
    pub(super) fn content(&self) -> Element<'_, Msg> {
        let s = &self.state;
        let l = s.language;
        let mut body = w::column::with_capacity(3)
            .spacing(18)
            .padding(iced::Padding::from([14, 24]).left(8));
        if self.expanded {
            return body.push(self.results()).width(Fill).height(Fill).into();
        }
        {
            let head = w::column::with_capacity(3)
                .spacing(5)
                .width(Fill)
                .push(text::caption_heading(s.page.tool()))
                .push(text::title2(labels::heading(s.page, l)))
                .push(text::body(labels::hint(s.page, l)));
            body = body.push(
                w::row::with_capacity(2)
                    .align_y(Alignment::Center)
                    .spacing(16)
                    .push(head)
                    .push(
                        w::icon(icon::from_svg_bytes(
                            &include_bytes!("../../assets/dwarfs.svg")[..],
                        ))
                        .size(80),
                    ),
            );
            let mut form = w::column::with_capacity(5).spacing(14);
            for &field in s.page.fields() {
                form = form.push(self.field(field));
            }
            if s.page == Page::Attributes {
                form = form.push(
                    w::column::with_capacity(2)
                        .spacing(5)
                        .push(text::heading(l.text(Key::Value)))
                        .push(w::text_input("", self.value.as_str()).on_input(Msg::Value)),
                );
            }
            body = body.push(
                w::container(form.push(self.actions()))
                    .width(Fill)
                    .padding(18)
                    .class(theme::Container::Card),
            );
        }
        body = body.push(self.results());
        w::scrollable(body.width(Fill)).height(Fill).into()
    }
    fn field(&self, f: Field) -> Element<'_, Msg> {
        let s = &self.state;
        let l = s.language;
        let mut col = w::column::with_capacity(2).spacing(5);
        if f == Field::Level {
            let mut levels = w::row::with_capacity(10).spacing(4).width(Fill);
            for n in ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"] {
                let button = if s.field(f) == n {
                    b::suggested(n)
                } else {
                    b::standard(n)
                };
                levels = levels.push(
                    button
                        .padding([6, 8])
                        .width(Fill)
                        .on_press_maybe((!s.busy()).then(|| Msg::Input(f, n.into()))),
                );
            }
            return col
                .push(
                    w::row::with_capacity(3)
                        .align_y(Alignment::Center)
                        .push(text::heading(f.label_in(l)))
                        .push(space().width(Fill))
                        .push(text::caption(l.text(Key::CompressionHint))),
                )
                .push(levels)
                .into();
        }
        let placeholder = match f {
            Field::Image | Field::Archive => "archive.dwarfs",
            Field::Pattern => "*.txt",
            Field::Attribute => "user.comment",
            _ => "…",
        };
        let mut input = w::text_input(placeholder, s.field(f)).width(Fill);
        if !s.busy() {
            input = input.on_input(move |v| Msg::Input(f, v));
        }
        let mut row = w::row::with_capacity(2)
            .spacing(8)
            .align_y(Alignment::Center)
            .push(input);
        if f.has_picker() {
            row = row.push(
                b::standard(l.text(Key::Browse))
                    .leading_icon(icon::from_name("folder-open-symbolic"))
                    .on_press_maybe((!s.busy()).then_some(Msg::Browse(f))),
            );
        }
        col = col.push(text::heading(f.label_in(l))).push(row);
        col.into()
    }
    fn actions(&self) -> Element<'_, Msg> {
        let s = &self.state;
        let l = s.language;

        let mut row = w::row::with_capacity(6)
            .spacing(8)
            .align_y(Alignment::Center);
        if self.picker.is_some() {
            return text(l.text(Key::RunningPicker)).into();
        }
        if s.busy() {
            if let Some(percent) = s.percent {
                row = row
                    .push(w::determinate_linear(f32::from(percent) / 100.).width(Fill))
                    .push(text(format!("{percent}%")));
            } else {
                row = row
                    .push(text(s.status.label_in(l)))
                    .push(space().width(Fill));
            }
            return row
                .push(b::destructive(l.text(Key::Cancel)).on_press_maybe(
                    (s.cancellable() && s.status != Status::Cancelling).then_some(Msg::Cancel),
                ))
                .into();
        }
        for (i, &action) in s.page.actions().iter().enumerate() {
            let label = action.label_in(l);
            let button = if i == 0 {
                b::suggested(label)
            } else {
                b::standard(label)
            };
            row = row.push(button.on_press(Msg::Run(action)));
        }
        if s.page == Page::Attributes {
            let valid = crate::operations::valid_attribute_name(s.field(Field::Attribute))
                && !s.field(Field::LocalPath).is_empty();
            row = row
                .push(
                    b::standard(l.text(Key::Write))
                        .on_press_maybe(valid.then_some(Msg::Confirm(Edit::Set))),
                )
                .push(
                    b::destructive(l.text(Key::Remove))
                        .on_press_maybe(valid.then_some(Msg::Confirm(Edit::Remove))),
                );
        }
        let actions = row.wrap();
        if s.page != Page::Inspect {
            return actions.into();
        }
        let formats = vec![l.text(Key::FileList), "JSON", "SHA-256"];
        let save = w::row::with_capacity(2)
            .spacing(8)
            .align_y(Alignment::Center)
            .push(w::dropdown(formats, Some(self.report), Msg::Report))
            .push(b::standard(l.text(Key::SaveReport)).on_press(Msg::Save));
        w::column::with_capacity(2)
            .spacing(12)
            .push(actions)
            .push(save)
            .into()
    }
    pub(super) fn filtered(&self) -> Cow<'_, str> {
        let log = &self.state.output;
        if self.filter.is_empty() {
            return Cow::Borrowed(log);
        }
        let needle = self.filter.to_lowercase();
        let mut matches = String::new();
        for line in log
            .lines()
            .filter(|line| line.to_lowercase().contains(&needle))
        {
            if !matches.is_empty() {
                matches.push('\n');
            }
            matches.push_str(line);
        }
        Cow::Owned(matches)
    }
    fn results(&self) -> Element<'_, Msg> {
        let s = &self.state;
        let l = s.language;
        let status = text::body(s.status.label_in(l));
        let status = match s.status {
            Status::Done => status.class(theme::Text::Accent),
            Status::Failed => status.class(theme::Text::Color(
                theme::active().cosmic().destructive_color().into(),
            )),
            _ => status,
        };
        let mut bar = w::row::with_capacity(6)
            .align_y(Alignment::Center)
            .spacing(8)
            .push(text::heading(l.text(Key::Output)))
            .push(space().width(Fill))
            .push(status);
        if s.output.is_empty() && !self.expanded {
            return bar.into();
        }
        let expand = if self.expanded {
            l.text(Key::Back)
        } else {
            l.text(Key::Expand)
        };
        if !s.busy() || self.expanded {
            bar = bar.push(b::standard(expand).on_press(Msg::Expand));
        }
        let toolbar = w::row::with_capacity(3)
            .spacing(8)
            .align_y(Alignment::Center)
            .push(
                w::search_input(l.text(Key::Filter), self.filter.as_str())
                    .id(super::filter_id())
                    .on_input(Msg::Filter),
            )
            .push(b::standard(l.text(Key::Copy)).on_press(Msg::Copy))
            .push(b::text(l.text(Key::Clear)).on_press_maybe((!s.busy()).then_some(Msg::Clear)));
        let log = self.filtered();
        let count = (!self.filter.is_empty() && !log.is_empty())
            .then(|| l.count(crate::locale::CountKey::MatchingLines, log.lines().count()));
        let value = if log.is_empty() {
            Cow::Borrowed(l.text(Key::NoMatches))
        } else {
            log
        };
        let output = w::container(text(value).font(Font::MONOSPACE).size(14))
            .padding(14)
            .width(Fill)
            .class(theme::Container::Card);
        let output: Element<'_, Msg> = if self.expanded {
            w::scrollable(output).height(Fill).into()
        } else {
            output.into()
        };
        w::column::with_capacity(3)
            .spacing(10)
            .push(bar)
            .push(toolbar)
            .push_maybe(count.map(text::caption))
            .push(output)
            .into()
    }
}
