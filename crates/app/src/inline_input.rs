//! Single-line inline text input (Find bar, command palette filter, chat).

use std::ops::Range;

use gpui::{
    actions, div, fill, point, prelude::*, px, relative, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, Element, ElementInputHandler, Entity, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, GlobalElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, SharedString, Style, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, WrappedLine,
};
use photonix_i18n::t;

use crate::actions::{Copy, Cut, InlineInputCancel, InlineInputConfirm, Paste};
use crate::color_util::{theme_token, theme_token_alpha};
use crate::text_util::normalize_text_runs;

actions!(
    inline_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        Home,
        End,
        SelectHome,
        SelectEnd,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        InsertNewline
    ]
);

fn is_inline_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineInputEvent {
    Changed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineInputLayout {
    SingleLine,
    Multiline { visible_lines: u32 },
}

pub struct InlineInput {
    focus_handle: FocusHandle,
    pub value: String,
    pub placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    pub layout: InlineInputLayout,
    /// UTF-8 byte range of IME composition (marked) text.
    marked_range: Option<Range<usize>>,
    is_selecting: bool,
    last_lines: Vec<WrappedLine>,
    last_bounds: Option<Bounds<Pixels>>,
    last_text_origin: Point<Pixels>,
    last_line_height: Pixels,
    /// When true, Enter sends (ChatInput); Shift+Enter inserts a newline.
    enter_sends: bool,
    /// Compact height (~24px) for tree filters and similar chrome fields.
    compact: bool,
    /// Password-style masked value.
    masked: bool,
    /// Distinct GPUI element id when several inputs share a parent.
    element_id: SharedString,
    /// No chrome border/fill — parent (chat composer) supplies the surface.
    plain: bool,
    caret_blink: crate::caret::CaretBlink,
}

impl EventEmitter<InlineInputEvent> for InlineInput {}

impl InlineInput {
    pub fn new(cx: &mut Context<Self>, placeholder_key: &str) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            value: String::new(),
            placeholder: t(placeholder_key).into(),
            selected_range: 0..0,
            selection_reversed: false,
            layout: InlineInputLayout::SingleLine,
            marked_range: None,
            is_selecting: false,
            last_lines: Vec::new(),
            last_bounds: None,
            last_text_origin: point(px(0.), px(0.)),
            last_line_height: px(0.),
            enter_sends: false,
            compact: false,
            masked: false,
            element_id: SharedString::from("inline-input"),
            plain: false,
            caret_blink: crate::caret::CaretBlink::default(),
        }
    }

    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    pub fn multiline(mut self, visible_lines: u32) -> Self {
        self.layout = InlineInputLayout::Multiline {
            visible_lines: visible_lines.max(1),
        };
        self
    }

    pub fn send_on_enter(mut self) -> Self {
        self.enter_sends = true;
        self
    }

    pub fn set_placeholder_key(&mut self, key: &str) {
        self.placeholder = t(key).into();
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn masked(mut self) -> Self {
        self.masked = true;
        self
    }

    pub fn with_id(mut self, id: impl Into<SharedString>) -> Self {
        self.element_id = id.into();
        self
    }

    fn display_text(&self) -> SharedString {
        if self.masked && !self.value.is_empty() {
            SharedString::from("•".repeat(self.value.len()))
        } else {
            SharedString::from(self.value.clone())
        }
    }

    fn key_context_name(&self) -> &'static str {
        match self.layout {
            InlineInputLayout::SingleLine => "InlineInput",
            InlineInputLayout::Multiline { .. } if self.enter_sends => "ChatInput",
            InlineInputLayout::Multiline { .. } => "MultilineInput",
        }
    }

    fn computed_height(&self, window: &Window) -> Pixels {
        if self.compact {
            return px((crate::ui::metrics::metrics().tree_row_h + 2.).clamp(20., 24.));
        }
        if self.plain {
            match self.layout {
                InlineInputLayout::SingleLine => window.line_height(),
                InlineInputLayout::Multiline { visible_lines } => {
                    let actual_lines = self.last_lines.len().max(1) as u32;
                    let lines_to_show = actual_lines.min(visible_lines).max(1);
                    window.line_height() * lines_to_show as f32 + px(4.)
                }
            }
        } else {
            match self.layout {
                InlineInputLayout::SingleLine => crate::ui::metrics::input_h(),
                InlineInputLayout::Multiline { visible_lines } => {
                    let actual_lines = self.last_lines.len().max(1) as u32;
                    let lines_to_show = actual_lines.min(visible_lines).max(1);
                    window.line_height() * lines_to_show as f32 + px(4.)
                }
            }
        }
    }

    pub fn set_value(&mut self, value: String) {
        let end = value.len();
        self.value = value;
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
    }

    /// Insert at the caret (or replace the selection).
    pub fn insert_str(&mut self, text: &str, cx: &mut Context<Self>) {
        let range = self.selected_range.clone();
        let start = range.start.min(self.value.len());
        let end = range.end.min(self.value.len());
        let start = if self.value.is_char_boundary(start) {
            start
        } else {
            self.previous_boundary(start)
        };
        let end = if self.value.is_char_boundary(end) {
            end
        } else {
            self.next_boundary(end)
        };
        let before = &self.value[..start];
        let after = &self.value[end..];
        self.value = format!("{before}{text}{after}");
        let new_end = start + text.len();
        self.selected_range = new_end..new_end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.caret_blink.reset();
        cx.notify();
        cx.emit(InlineInputEvent::Changed);
    }

    pub fn ime_composing(&self) -> bool {
        self.marked_range.is_some()
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.value.len());
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.caret_blink.reset();
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.value.len());
        if self.selection_reversed {
            self.selected_range.start = offset;
        } else {
            self.selected_range.end = offset;
        }
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.caret_blink.reset();
        cx.notify();
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.value
            .char_indices()
            .map(|(i, _)| i)
            .rfind(|&i| i < offset)
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.value
            .char_indices()
            .map(|(i, _)| i)
            .find(|&i| i > offset)
            .unwrap_or(self.value.len())
    }

    fn index_for_mouse_position(&self, position: gpui::Point<Pixels>) -> usize {
        if self.value.is_empty() {
            return 0;
        }
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        if position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.value.len();
        }
        if self.last_lines.is_empty() {
            return self.value.len();
        }

        let line_height = self.last_line_height;
        let line_idx = ((position.y - self.last_text_origin.y) / line_height)
            .max(0.)
            .floor() as usize;
        let line_idx = line_idx.min(self.last_lines.len().saturating_sub(1));

        let mut byte_offset = 0usize;
        for line in self.last_lines.iter().take(line_idx) {
            byte_offset += line.len();
        }

        let local_x = position.x - self.last_text_origin.x;
        let local_idx = self.last_lines[line_idx]
            .unwrapped_layout
            .closest_index_for_x(local_x);
        (byte_offset + local_idx).min(self.value.len())
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        let index = self.index_for_mouse_position(event.position);
        if event.modifiers.shift {
            self.select_to(index, cx);
        } else {
            self.move_to(index, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), cx);
        }
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn home(&mut self, _: &Home, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_start_offset(self.cursor_offset()), cx);
    }

    fn end(&mut self, _: &End, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_end_offset(self.cursor_offset()), cx);
    }

    fn select_home(&mut self, _: &SelectHome, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_start_offset(self.cursor_offset()), cx);
    }

    fn select_end(&mut self, _: &SelectEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_end_offset(self.cursor_offset()), cx);
    }

    fn word_left(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.previous_word(self.cursor_offset()), cx);
    }

    fn word_right(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.next_word(self.cursor_offset()), cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_word(self.cursor_offset()), cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_word(self.cursor_offset()), cx);
    }

    fn line_start_offset(&self, offset: usize) -> usize {
        let offset = offset.min(self.value.len());
        self.value[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }

    fn line_end_offset(&self, offset: usize) -> usize {
        let offset = offset.min(self.value.len());
        self.value[offset..]
            .find('\n')
            .map(|i| offset + i)
            .unwrap_or(self.value.len())
    }

    fn previous_word(&self, offset: usize) -> usize {
        let offset = offset.min(self.value.len());
        if offset == 0 {
            return 0;
        }
        let chars: Vec<(usize, char)> = self.value[..offset].char_indices().collect();
        let mut i = chars.len();
        while i > 0 && !is_inline_word_char(chars[i - 1].1) {
            i -= 1;
        }
        while i > 0 && is_inline_word_char(chars[i - 1].1) {
            i -= 1;
        }
        if i < chars.len() {
            chars[i].0
        } else {
            0
        }
    }

    fn next_word(&self, offset: usize) -> usize {
        let offset = offset.min(self.value.len());
        let rest = &self.value[offset..];
        let chars: Vec<(usize, char)> = rest.char_indices().collect();
        if chars.is_empty() {
            return self.value.len();
        }
        let mut i = 0usize;
        if is_inline_word_char(chars[0].1) {
            while i < chars.len() && is_inline_word_char(chars[i].1) {
                i += 1;
            }
        } else {
            while i < chars.len() && !is_inline_word_char(chars[i].1) {
                i += 1;
            }
            while i < chars.len() && is_inline_word_char(chars[i].1) {
                i += 1;
            }
        }
        if i < chars.len() {
            offset + chars[i].0
        } else {
            self.value.len()
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
        self.select_to(self.value.len(), cx);
    }

    fn insert_newline(&mut self, _: &InsertNewline, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.layout, InlineInputLayout::Multiline { .. }) {
            return;
        }
        if self.ime_composing() {
            return;
        }
        self.replace_text_in_range(None, "\n", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = crate::text_util::read_clipboard_text(cx) else {
            return;
        };
        let text = if matches!(self.layout, InlineInputLayout::Multiline { .. }) {
            text
        } else {
            text.replace('\n', "")
        };
        if text.is_empty() {
            return;
        }
        self.replace_text_in_range(None, &text, window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.value[self.selected_range.clone()].to_string(),
            ));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.value[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn byte_to_line_local(&self, byte_index: usize) -> (usize, usize) {
        let mut offset = 0usize;
        for (i, line) in self.last_lines.iter().enumerate() {
            let len = line.len();
            if byte_index <= offset + len {
                return (i, byte_index.saturating_sub(offset));
            }
            offset += len;
        }
        let last = self.last_lines.len().saturating_sub(1);
        (
            last,
            self.last_lines
                .get(last)
                .map(|line| line.len())
                .unwrap_or(0),
        )
    }
}

impl Focusable for InlineInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn byte_to_utf16_offset(text: &str, byte_index: usize) -> usize {
    text[..byte_index.min(text.len())].encode_utf16().count()
}

fn utf16_to_byte_range(text: &str, range_utf16: Range<usize>) -> Range<usize> {
    let mut utf16 = 0usize;
    let mut start_byte = 0usize;
    let mut end_byte = text.len();
    let mut found_start = false;
    for (byte_idx, ch) in text.char_indices() {
        if !found_start && utf16 >= range_utf16.start {
            start_byte = byte_idx;
            found_start = true;
        }
        if utf16 >= range_utf16.end {
            end_byte = byte_idx;
            break;
        }
        utf16 += ch.len_utf16();
    }
    start_byte..end_byte
}

fn byte_to_utf16_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = byte_to_utf16_offset(text, range.start);
    let end = byte_to_utf16_offset(text, range.end);
    start..end
}

impl EntityInputHandler for InlineInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = utf16_to_byte_range(&self.value, range_utf16);
        actual_range.replace(byte_to_utf16_range(&self.value, range.clone()));
        Some(self.value[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: byte_to_utf16_range(&self.value, self.selected_range.clone()),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| byte_to_utf16_range(&self.value, range.clone()))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| utf16_to_byte_range(&self.value, r.clone()))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        let before = &self.value[..range.start];
        let after = &self.value[range.end..];
        self.value = format!("{before}{new_text}{after}");
        let new_end = range.start + new_text.len();
        self.selected_range = new_end..new_end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.caret_blink.reset();
        cx.notify();
        cx.emit(InlineInputEvent::Changed);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| utf16_to_byte_range(&self.value, r.clone()))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        let before = &self.value[..range.start];
        let after = &self.value[range.end..];
        self.value = format!("{before}{new_text}{after}");

        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(range.start..range.start + new_text.len());
        }

        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| utf16_to_byte_range(&self.value, r.clone()))
            .map(|new_range| new_range.start + range.start..new_range.end + range.start)
            .unwrap_or_else(|| {
                let end = range.start + new_text.len();
                end..end
            });
        self.selection_reversed = false;
        self.caret_blink.reset();
        cx.notify();
        cx.emit(InlineInputEvent::Changed);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.last_lines.is_empty() {
            return None;
        }
        let range = utf16_to_byte_range(&self.value, range_utf16);
        let (start_line, start_local) = self.byte_to_line_local(range.start);
        let (end_line, end_local) = self.byte_to_line_local(range.end);
        let line_height = self.last_line_height;
        let text_left = element_bounds.left() + crate::ui::metrics::space_sm();

        let start_x = self.last_lines[start_line]
            .unwrapped_layout
            .x_for_index(start_local);
        let end_x = self.last_lines[end_line]
            .unwrapped_layout
            .x_for_index(end_local);

        Some(Bounds::from_corners(
            point(
                text_left + start_x,
                self.last_text_origin.y + line_height * start_line as f32,
            ),
            point(
                text_left + end_x,
                self.last_text_origin.y + line_height * (end_line as f32 + 1.),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let byte_index = self.index_for_mouse_position(point);
        Some(byte_to_utf16_offset(&self.value, byte_index))
    }
}

struct InlineInputElement {
    input: Entity<InlineInput>,
}

impl InlineInputElement {
    fn new(input: Entity<InlineInput>) -> Self {
        Self { input }
    }
}

struct InlineInputPrepaint {
    lines: Vec<WrappedLine>,
    cursor_byte: usize,
    selection: Option<Range<usize>>,
    focused: bool,
    text_origin: Point<Pixels>,
    line_height: Pixels,
}

impl IntoElement for InlineInputElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for InlineInputElement {
    type RequestLayoutState = ();
    type PrepaintState = InlineInputPrepaint;

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let height = self.input.read(cx).computed_height(window);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = height.into();
        style.flex_grow = 1.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);
        let style = window.text_style();
        let (display, color) = if input.value.is_empty() && input.marked_range.is_none() {
            (input.placeholder.clone(), theme_token("chrome.muted"))
        } else {
            (input.display_text(), theme_token("fg.primary"))
        };

        let base_run = TextRun {
            len: display.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let fallback_run = base_run.clone();

        let runs = if let Some(marked) = input.marked_range.as_ref() {
            let mut out = Vec::new();
            if marked.start > 0 {
                out.push(TextRun {
                    len: marked.start,
                    ..fallback_run.clone()
                });
            }
            if marked.end > marked.start {
                out.push(TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.0),
                        wavy: false,
                    }),
                    ..fallback_run.clone()
                });
            }
            if marked.end < display.len() {
                out.push(TextRun {
                    len: display.len() - marked.end,
                    ..fallback_run.clone()
                });
            }
            normalize_text_runs(display.as_str(), out, fallback_run)
        } else {
            normalize_text_runs(display.as_str(), vec![base_run], fallback_run)
        };

        let font_size = style.font_size.to_pixels(window.rem_size());
        let multiline = matches!(input.layout, InlineInputLayout::Multiline { .. });
        let pad_h = if input.plain {
            px(2.)
        } else if input.compact {
            px(3.)
        } else {
            px(5.)
        };
        let wrap_width = (bounds.size.width - pad_h * 2.).max(px(1.));
        let line_clamp = match input.layout {
            InlineInputLayout::SingleLine => None,
            InlineInputLayout::Multiline { visible_lines } => Some(visible_lines as usize),
        };
        let lines = window
            .text_system()
            .shape_text(display, font_size, &runs, Some(wrap_width), line_clamp)
            .unwrap_or_default();

        let line_height = window.line_height();
        let content_lines = lines.len().max(1);
        let text_top = if multiline {
            let content_height = line_height * content_lines as f32;
            if input.plain {
                bounds.top() + px(2.)
            } else {
                bounds.top() + (bounds.size.height - content_height).max(px(0.)) * 0.5
            }
        } else {
            bounds.top() + (bounds.size.height - line_height) * 0.5
        };
        let text_origin = point(bounds.left() + pad_h, text_top);
        let focused = input.focus_handle.is_focused(window);
        let selection = if input.selected_range.is_empty() {
            None
        } else {
            Some(input.selected_range.clone())
        };

        InlineInputPrepaint {
            lines: lines.to_vec(),
            cursor_byte: input.cursor_offset(),
            selection,
            focused,
            text_origin,
            line_height,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.input.read(cx).focus_handle(cx);
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        let line_height = prepaint.line_height;
        let text_origin = prepaint.text_origin;
        let pad_h = if self.input.read(cx).plain {
            px(1.)
        } else if self.input.read(cx).compact {
            px(3.)
        } else {
            px(5.)
        };
        let text_bounds = Bounds::new(
            text_origin,
            size(
                (bounds.size.width - pad_h * 2.).max(px(0.)),
                bounds.size.height.max(px(0.)),
            ),
        );

        if let Some(selection) = prepaint.selection.clone() {
            let (start_line, start_local) = byte_to_line_local(&prepaint.lines, selection.start);
            let (end_line, end_local) = byte_to_line_local(&prepaint.lines, selection.end);
            if let (Some(start_line_obj), Some(end_line_obj)) =
                (prepaint.lines.get(start_line), prepaint.lines.get(end_line))
            {
                let sel_left =
                    text_origin.x + start_line_obj.unwrapped_layout.x_for_index(start_local);
                let sel_right =
                    text_origin.x + end_line_obj.unwrapped_layout.x_for_index(end_local);
                let sel_top = text_origin.y + line_height * start_line as f32;
                let sel_bottom = text_origin.y + line_height * (end_line as f32 + 1.);
                window.paint_quad(fill(
                    Bounds::from_corners(point(sel_left, sel_top), point(sel_right, sel_bottom)),
                    theme_token_alpha("editor.selection", 0.45),
                ));
            }
        }

        for (i, line) in prepaint.lines.iter().enumerate() {
            let origin = point(text_origin.x, text_origin.y + line_height * i as f32);
            let _ = line.paint(
                origin,
                line_height,
                TextAlign::Left,
                Some(text_bounds),
                window,
                cx,
            );
        }

        if prepaint.focused
            && prepaint.selection.is_none()
            && self.input.read(cx).caret_blink.visible()
        {
            let (line_idx, local_byte) = byte_to_line_local(&prepaint.lines, prepaint.cursor_byte);
            if let Some(line) = prepaint.lines.get(line_idx) {
                let cursor_x = line.unwrapped_layout.x_for_index(local_byte);
                let cursor_y = text_origin.y + line_height * line_idx as f32;
                crate::caret::paint_caret(
                    window,
                    point(text_origin.x + cursor_x, cursor_y),
                    line_height,
                );
            }
        }

        self.input.update(cx, |input, _| {
            input.last_lines = prepaint.lines.clone();
            input.last_bounds = Some(bounds);
            input.last_text_origin = text_origin;
            input.last_line_height = line_height;
        });
    }
}

fn byte_to_line_local(lines: &[WrappedLine], byte_index: usize) -> (usize, usize) {
    let mut offset = 0usize;
    for (i, line) in lines.iter().enumerate() {
        let len = line.len();
        if byte_index <= offset + len {
            return (i, byte_index.saturating_sub(offset));
        }
        offset += len;
    }
    let last = lines.len().saturating_sub(1);
    (last, lines.get(last).map(|line| line.len()).unwrap_or(0))
}

impl Render for InlineInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = theme_token("chrome.bg");
        let border = theme_token("chrome.border");
        let focus_border = crate::ui::style::focus_ring();
        let focused = self.focus_handle.is_focused(window);
        self.caret_blink.on_focus_change(focused);
        self.caret_blink
            .start_if_needed(cx, |input| &mut input.caret_blink);
        let height = self.computed_height(window);
        let multiline = matches!(self.layout, InlineInputLayout::Multiline { .. });
        let key_context = self.key_context_name();
        let plain = self.plain;

        div()
            .id(self.element_id.clone())
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .w_full()
            .min_h(height)
            .h(height)
            .flex_shrink_0()
            .overflow_hidden()
            .when(!plain, |el| {
                el.bg(bg)
                    .border_1()
                    .border_color(if focused { focus_border } else { border })
            })
            .when(self.compact, |el| {
                el.rounded(crate::ui::metrics::radius_sm()).text_xs()
            })
            .when(!self.compact && !plain, |el| el.rounded_md().text_sm())
            .when(!self.compact && plain, |el| el.text_sm())
            .track_focus(&self.focus_handle)
            .key_context(key_context)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    cx.focus_self(window);
                    this.on_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::insert_newline))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .when(!multiline, |el| {
                el.on_action(cx.listener(|_, _: &InlineInputConfirm, _, cx| {
                    cx.propagate();
                }))
                .on_action(cx.listener(|_, _: &InlineInputCancel, _, cx| {
                    cx.propagate();
                }))
            })
            .child(InlineInputElement::new(cx.entity().clone()))
    }
}

pub fn register_inline_input_bindings(cx: &mut App) {
    use crate::actions::{ChatCancel, ChatSend, DismissOverlay};
    use gpui::KeyBinding;

    fn edit_keys(context: &'static str) -> Vec<KeyBinding> {
        vec![
            KeyBinding::new("backspace", Backspace, Some(context)),
            KeyBinding::new("delete", Delete, Some(context)),
            KeyBinding::new("left", Left, Some(context)),
            KeyBinding::new("right", Right, Some(context)),
            KeyBinding::new("shift-left", SelectLeft, Some(context)),
            KeyBinding::new("shift-right", SelectRight, Some(context)),
            KeyBinding::new("home", Home, Some(context)),
            KeyBinding::new("end", End, Some(context)),
            KeyBinding::new("shift-home", SelectHome, Some(context)),
            KeyBinding::new("shift-end", SelectEnd, Some(context)),
            KeyBinding::new("ctrl-left", WordLeft, Some(context)),
            KeyBinding::new("ctrl-right", WordRight, Some(context)),
            KeyBinding::new("ctrl-shift-left", SelectWordLeft, Some(context)),
            KeyBinding::new("ctrl-shift-right", SelectWordRight, Some(context)),
            KeyBinding::new("ctrl-a", SelectAll, Some(context)),
            KeyBinding::new("ctrl-c", Copy, Some(context)),
            KeyBinding::new("ctrl-x", Cut, Some(context)),
            KeyBinding::new("ctrl-v", Paste, Some(context)),
        ]
    }

    let mut keys = vec![
        KeyBinding::new("enter", InlineInputConfirm, Some("InlineInput")),
        KeyBinding::new("escape", DismissOverlay, Some("InlineInput")),
        KeyBinding::new("enter", InsertNewline, Some("MultilineInput")),
        KeyBinding::new("enter", ChatSend, Some("ChatInput")),
        KeyBinding::new("shift-enter", InsertNewline, Some("ChatInput")),
        KeyBinding::new("ctrl-enter", ChatSend, Some("ChatInput")),
        KeyBinding::new("escape", ChatCancel, Some("ChatInput")),
    ];
    keys.extend(edit_keys("InlineInput"));
    keys.extend(edit_keys("MultilineInput"));
    keys.extend(edit_keys("ChatInput"));
    cx.bind_keys(keys);
}
