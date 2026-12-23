//! Keyboard focus, text editing commands and caret timing.
use super::{Content, Cursor, Element, ImeEvent, KeyEvent, NodeId, PointerEvent, Rect, Ui, field};
use crate::Key;
use fused_renderer::Edit;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

const BLINK: Duration = Duration::from_millis(530);
const MULTI_CLICK: Duration = Duration::from_millis(400);

pub(super) struct Focus {
    id: Option<NodeId>,
    /// Buttons show a ring only after keyboard navigation.
    ring: bool,
    /// The window itself has keyboard focus.
    active: bool,
    /// The caret stays solid for a moment after each edit.
    since: Instant,
    selecting: bool,
    last_press: Option<(Instant, (f32, f32))>,
    clicks: u32,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            id: None,
            ring: false,
            active: true,
            since: Instant::now(),
            selecting: false,
            last_press: None,
            clicks: 0,
        }
    }
}

/// A control that can take focus.
struct Stop {
    id: NodeId,
    /// Group of a radio button.
    group: Option<usize>,
    checked: bool,
}

/// Focus state needed while drawing.
pub(super) struct Paint {
    pub focus: Option<NodeId>,
    pub ring: bool,
    pub caret: bool,
}

impl Element {
    fn is_control(&self) -> bool {
        self.widget.is_some()
            || self.button.is_some()
            || matches!(
                self.content,
                Content::Input(_) | Content::Slider(_) | Content::Select(_)
            )
    }

    fn focusable(&self) -> bool {
        self.is_control() && !self.is_disabled()
    }

    /// Includes `current` even when it is disabled, so Tab continues from it.
    fn stops(&self, current: Option<NodeId>, out: &mut Vec<Stop>) {
        if self.hidden() {
            return;
        }
        if self.focusable() || self.is_control() && current == Some(self.id) {
            let (group, checked) = match &self.content {
                Content::Check(check) => (
                    check.radio.as_ref().and_then(|radio| radio.group),
                    check.on.get(),
                ),
                _ => (None, false),
            };
            out.push(Stop {
                id: self.id,
                group,
                checked,
            })
        }
        for child in self.children() {
            child.stops(current, out)
        }
    }

    /// Controls in the order of Tab. A group of radio buttons is one stop:
    /// the focused button, or else the checked one, or else the first.
    fn tab_stops(&self, current: Option<NodeId>) -> Vec<NodeId> {
        let mut stops = Vec::new();
        self.stops(current, &mut stops);
        let mut groups = BTreeMap::new();
        for stop in &stops {
            let Some(group) = stop.group else { continue };
            let rank = (current == Some(stop.id), stop.checked);
            let best = groups.entry(group).or_insert((rank, stop.id));
            if rank > best.0 {
                *best = (rank, stop.id)
            }
        }
        stops.retain(|stop| stop.group.is_none_or(|group| groups[&group].1 == stop.id));
        stops.into_iter().map(|stop| stop.id).collect()
    }

    pub(super) fn find(&self, id: NodeId) -> Option<&Element> {
        if self.id == id {
            return Some(self);
        }
        self.children().iter().find_map(|child| child.find(id))
    }

    pub(super) fn find_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        if self.id == id {
            return Some(self);
        }
        match &mut self.content {
            Content::Flex { children, .. } => {
                children.iter_mut().find_map(|child| child.find_mut(id))
            }
            _ => None,
        }
    }

    fn first_control(&self) -> Option<&Element> {
        if self.hidden() {
            None
        } else if self.is_control() {
            Some(self)
        } else {
            self.children().iter().find_map(Element::first_control)
        }
    }

    /// Whether a visible control, even a disabled one, covers a point.
    fn covers(&self, point: (f32, f32)) -> bool {
        if self.hidden() || self.scroll.clips() && !self.bounds.contains(point) {
            return false;
        }
        if self.is_control() {
            return self.bounds.contains(point);
        }
        self.children().iter().any(|child| child.covers(point))
    }

    /// The control that this label stands for at a point outside controls.
    pub(super) fn labelled_at(&self, point: (f32, f32)) -> Option<&Element> {
        if !self.labels || !self.bounds.contains(point) || self.covers(point) {
            return None;
        }
        self.first_control()
    }

    /// Topmost visible control under a point.
    pub(super) fn control_at(&self, point: (f32, f32)) -> Option<&Element> {
        if self.hidden() || self.scroll.clips() && !self.bounds.contains(point) {
            return None;
        }
        if self.is_control() {
            return (self.focusable() && self.bounds.contains(point)).then_some(self);
        }
        self.children()
            .iter()
            .rev()
            .find_map(|child| child.control_at(point))
            .or_else(|| {
                self.labelled_at(point)
                    .filter(|control| control.focusable())
            })
    }
}

impl Ui {
    /// Element that receives keyboard input.
    pub fn focused(&self) -> Option<NodeId> {
        self.focus.id
    }

    /// Move keyboard focus. Ids of missing or non-interactive elements clear it.
    pub fn set_focus(&mut self, id: Option<NodeId>) {
        let id = id.filter(|&id| self.root.find(id).is_some_and(Element::focusable));
        if id != self.focus.id {
            if let Some(widget) = self
                .focus
                .id
                .and_then(|id| self.root.find(id))
                .and_then(|node| node.widget.as_ref())
            {
                widget.borrow_mut().window_focus(false);
            }
            self.edit(Edit::ClearCompose);
            self.focus.selecting = false;
        }
        let changed = self.focus.id != id;
        self.focus.id = id;
        if changed
            && self.focus.active
            && let Some(widget) = id
                .and_then(|id| self.root.find(id))
                .and_then(|node| node.widget.as_ref())
        {
            widget.borrow_mut().window_focus(true);
        }
        self.focus.since = Instant::now();
        if let Some(id) = id {
            self.root.reveal(id, false);
        }
    }

    pub(super) fn forget_removed_focus(&mut self) {
        if let Some(id) = self.focus.id
            && self.root.find(id).is_none()
        {
            self.focus.id = None;
            self.focus.selecting = false;
        }
    }

    /// A focused control that becomes disabled keeps its place in the tab
    /// order but stops editing.
    pub(super) fn release_disabled(&mut self) {
        let Some(node) = self.focus.id.and_then(|id| self.root.find(id)) else {
            return;
        };
        if node.is_disabled() {
            let composing = matches!(&node.content, Content::Input(field) if field.composing());
            self.focus.selecting = false;
            if composing {
                if let Some(widget) = self
                    .focus
                    .id
                    .and_then(|id| self.root.find(id))
                    .and_then(|node| node.widget.as_ref())
                {
                    widget.borrow_mut().window_focus(false);
                }
                self.edit(Edit::ClearCompose);
            }
        }
    }

    pub(super) fn step_focus(&mut self, backwards: bool) -> bool {
        let stops = self.root.tab_stops(self.focus.id);
        if stops.is_empty() {
            return false;
        }
        let current = stops.iter().position(|id| Some(*id) == self.focus.id);
        let next = match (current, backwards) {
            (Some(i), false) => (i + 1) % stops.len(),
            (Some(i), true) => (i + stops.len() - 1) % stops.len(),
            (None, false) => 0,
            (None, true) => stops.len() - 1,
        };
        self.focus.ring = true;
        self.set_focus(Some(stops[next]));
        // Tab selects a single line, ready to be replaced.
        if !self.focused_multiline() {
            self.edit(Edit::SelectAll);
        }
        true
    }

    /// Choose the next or the previous radio button of the focused group.
    fn step_radio(&mut self, id: NodeId, backwards: bool) -> bool {
        let mut stops = Vec::new();
        self.root.stops(Some(id), &mut stops);
        let group = stops
            .iter()
            .find(|stop| stop.id == id)
            .and_then(|s| s.group);
        if group.is_none() {
            return false;
        }
        stops.retain(|stop| stop.group == group);
        let current = stops.iter().position(|stop| stop.id == id).unwrap_or(0);
        let step = if backwards { stops.len() - 1 } else { 1 };
        let next = stops[(current + step) % stops.len()].id;
        self.focus.ring = true;
        self.set_focus(Some(next));
        if let Some(button) = self.root.find_mut(next).and_then(|n| n.button.as_mut()) {
            fused_reactive::batch(&mut button.action);
        }
        true
    }

    fn focused_multiline(&self) -> bool {
        let node = self.focus.id.and_then(|id| self.root.find(id));
        node.is_some_and(|n| matches!(&n.content, Content::Input(field) if field.multiline()))
    }

    /// Apply an edit to the focused input, if there is one.
    fn edit(&mut self, edit: Edit) -> bool {
        let Some(node) = self.focus.id.and_then(|id| self.root.find_mut(id)) else {
            return false;
        };
        let Content::Input(field) = &mut node.content else {
            return false;
        };
        field.edit(&mut self.fonts, edit);
        node.show_caret();
        self.focus.since = Instant::now();
        true
    }

    /// Edit and scroll the input back into view.
    fn type_text(&mut self, edit: Edit) -> bool {
        // Typing between two clicks keeps them from counting as a double click.
        self.focus.last_press = None;
        let edited = self.edit(edit);
        if let Some(id) = self.focus.id.filter(|_| edited) {
            self.root.reveal(id, true);
        }
        edited
    }

    pub(super) fn press_key(&mut self, event: KeyEvent) -> bool {
        let shortcut = event.shortcut_char();
        if let Some(id) = self.focus.id
            && let Some(node) = self.root.find(id)
            && node.as_select().is_some()
            && !node.is_disabled()
            && event.key != Key::Tab
        {
            let used = !event.modifiers.command && self.select_key(id, &event);
            self.focus.ring |= used;
            return used;
        }
        let KeyEvent {
            key,
            text,
            modifiers,
            repeat,
            ..
        } = event;
        let tab = key == Key::Tab;
        let Some(node) = self.focus.id.and_then(|id| self.root.find_mut(id)) else {
            return tab && !modifiers.command && self.step_focus(modifiers.shift);
        };
        if let Content::Input(field) = &node.content
            && field.composing()
        {
            // The IME owns the keyboard until it commits or cancels.
            return false;
        }
        if tab {
            return !modifiers.command && self.step_focus(modifiers.shift);
        }
        if node.is_disabled() {
            return false;
        }
        if matches!(&node.content, Content::Check(check) if check.radio.is_some())
            && matches!(key, Key::Up | Key::Down | Key::Left | Key::Right)
        {
            let (id, backwards) = (node.id, matches!(key, Key::Up | Key::Left));
            return !modifiers.command && self.step_radio(id, backwards);
        }
        if let Some(button) = &mut node.button {
            // Enter does not toggle a checkbox.
            let enter = key == Key::Enter && !matches!(node.content, Content::Check(_));
            let activate = (enter || key == Key::Space) && !modifiers.command;
            if activate && !repeat {
                self.focus.ring = true;
                fused_reactive::batch(&mut button.action);
            }
            return activate;
        }
        if let Content::Slider(slider) = &mut node.content {
            let used = !modifiers.command && slider.key(&key);
            self.focus.ring |= used;
            return used;
        }
        let Content::Input(field) = &mut node.content else {
            return false;
        };
        let multiline = field.multiline();
        if key == Key::Enter && multiline {
            return !modifiers.command && self.type_text(Edit::Insert("\n"));
        }
        if key == Key::Enter {
            let Some(submit) = field.submit.as_mut().filter(|_| !repeat) else {
                return false;
            };
            fused_reactive::batch(submit);
            return true;
        }
        if let Some(motion) = field::motion(&key, modifiers, multiline) {
            return self.type_text(Edit::Move {
                motion,
                select: modifiers.shift,
            });
        }
        if let (Key::PageUp | Key::PageDown, true) = (&key, multiline) {
            let Some(caret) = field.caret_rect(node.bounds, 0.) else {
                return false;
            };
            // Keep one line of the previous page in view.
            let page = (node.bounds.height - 2. * caret.height).max(caret.height);
            let page = if key == Key::PageUp { -page } else { page };
            let middle = (caret.x, caret.y + caret.height / 2. + page);
            let (x, y) = field.offset(node.bounds, 0., middle);
            return self.type_text(if modifiers.shift {
                Edit::Extend(x, y)
            } else {
                Edit::Place(x, y)
            });
        }
        let word = modifiers.word;
        match key {
            Key::Backspace => return self.type_text(Edit::Backspace { word }),
            Key::Delete => return self.type_text(Edit::Delete { word }),
            _ => {}
        }
        if modifiers.command {
            let Some(letter) = shortcut else {
                return false;
            };
            return match letter {
                'z' | 'y' => {
                    let redo = letter == 'y' || modifiers.shift;
                    let changed = field.undo(&mut self.fonts, redo);
                    if changed {
                        node.show_caret();
                        let id = node.id;
                        self.focus.last_press = None;
                        self.focus.since = Instant::now();
                        self.root.reveal(id, true);
                    }
                    changed
                }
                'a' => self.edit(Edit::SelectAll),
                'c' | 'x' => {
                    let Some(selected) = field.selected() else {
                        return false;
                    };
                    self.clipboard.write(selected)
                        && letter == 'x'
                        && self.type_text(Edit::Insert(""))
                }
                'v' => match self.clipboard.read() {
                    Some(text) => self.type_text(Edit::Insert(&text)),
                    None => false,
                },
                _ => false,
            };
        }
        match text {
            Some(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
                self.type_text(Edit::Insert(&text))
            }
            _ => false,
        }
    }

    pub(super) fn compose(&mut self, event: ImeEvent) -> bool {
        // A late event must not edit an input that was just disabled.
        let node = self.focus.id.and_then(|id| self.root.find(id));
        if node.is_some_and(Element::is_disabled) {
            return false;
        }
        match event {
            ImeEvent::Compose(text, cursor) => self.type_text(Edit::Compose(&text, cursor)),
            ImeEvent::Commit(text) if text.is_empty() => self.type_text(Edit::ClearCompose),
            ImeEvent::Commit(text) => {
                self.edit(Edit::ClearCompose) && self.type_text(Edit::Insert(&text))
            }
        }
    }

    /// Place the caret, extend a selection, or move focus to a clicked control.
    pub(super) fn focus_pointer(&mut self, event: PointerEvent) -> bool {
        match event {
            PointerEvent::Press => {
                let target = self
                    .pointer_position
                    .and_then(|p| self.root.control_at(p))
                    .map(Element::id);
                let changed = target != self.focus.id || self.focus.ring;
                self.focus.ring = false;
                if target != self.focus.id {
                    self.focus.last_press = None;
                    self.set_focus(target);
                }
                self.press_text() || changed
            }
            PointerEvent::Move(x, y) if self.focus.selecting => match self.text_offset((x, y)) {
                Some((x, y)) => self.edit(Edit::Extend(x, y)),
                None => false,
            },
            PointerEvent::Release | PointerEvent::Cancel => {
                self.focus.selecting = false;
                false
            }
            _ => false,
        }
    }

    fn text_offset(&self, point: (f32, f32)) -> Option<(f32, f32)> {
        let node = self.root.find(self.focus.id?)?;
        match &node.content {
            Content::Input(field) => Some(field.offset(node.bounds, node.scroll.offset.1, point)),
            _ => None,
        }
    }

    /// One click places the caret, two select a word, three select the line.
    fn press_text(&mut self) -> bool {
        let Some(point) = self.pointer_position else {
            return false;
        };
        // A click on a label focuses its input and leaves the caret alone.
        let inside = |node: &Element| node.bounds.contains(point);
        if !self
            .focus
            .id
            .and_then(|id| self.root.find(id))
            .is_some_and(inside)
        {
            return false;
        }
        let Some((x, y)) = self.text_offset(point) else {
            return false;
        };
        let now = Instant::now();
        let again = self.focus.last_press.is_some_and(|(time, last)| {
            now - time < MULTI_CLICK
                && (last.0 - point.0).abs() < 4.
                && (last.1 - point.1).abs() < 4.
        });
        self.focus.clicks = if again { self.focus.clicks % 3 + 1 } else { 1 };
        self.focus.last_press = Some((now, point));
        self.focus.selecting = self.focus.clicks == 1;
        // A click ends any composition before moving the caret.
        self.edit(Edit::ClearCompose);
        self.edit(match self.focus.clicks {
            1 => Edit::Place(x, y),
            2 => Edit::SelectWord(x, y),
            _ => Edit::SelectLine(x, y),
        })
    }

    pub(super) fn activate(&mut self, active: bool) -> bool {
        if !active {
            if let Some(widget) = self
                .focus
                .id
                .and_then(|id| self.root.find(id))
                .and_then(|node| node.widget.as_ref())
            {
                widget.borrow_mut().window_focus(false);
            }
            self.edit(Edit::ClearCompose);
        }
        self.focus.active = active;
        self.focus.since = Instant::now();
        self.focus.id.is_some()
    }

    pub(super) fn paint_state(&self) -> Paint {
        let phase = self.focus.since.elapsed().as_millis() / BLINK.as_millis();
        Paint {
            focus: self.focus.id.filter(|_| self.focus.active),
            ring: self.focus.ring,
            caret: phase.is_multiple_of(2),
        }
    }

    pub(super) fn caret_area(&self) -> Option<Rect> {
        let node = self.root.find(self.focus.id?)?;
        if node.is_disabled() {
            return None;
        }
        match &node.content {
            // The IME can hide the caret while it composes. Report the field
            // then, because `None` would switch the IME off.
            Content::Input(field) => Some(
                field
                    .caret_rect(node.bounds, node.scroll.offset.1)
                    .unwrap_or(node.bounds),
            ),
            _ => None,
        }
    }

    pub(super) fn next_blink(&self) -> Option<Instant> {
        if !self.focus.active {
            return None;
        }
        self.caret_area()?;
        let phases = self.focus.since.elapsed().as_millis() / BLINK.as_millis() + 1;
        Some(self.focus.since + BLINK * u32::try_from(phases).unwrap_or(u32::MAX))
    }

    pub(super) fn cursor_at_pointer(&self) -> Cursor {
        if self.focus.selecting {
            return Cursor::Text;
        }
        if self.drag.is_some() {
            return Cursor::Default;
        }
        match self.pointer_position.and_then(|p| self.root.control_at(p)) {
            Some(node)
                if node.button.is_some()
                    || matches!(node.content, Content::Slider(_) | Content::Select(_)) =>
            {
                Cursor::Pointer
            }
            Some(node) if node.widget.is_some() => node.widget.as_ref().unwrap().borrow().cursor(),
            Some(node)
                if self
                    .pointer_position
                    .is_some_and(|p| node.bounds.contains(p)) =>
            {
                Cursor::Text
            }
            _ => Cursor::Default,
        }
    }
}
