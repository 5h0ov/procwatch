//! Browser-style page history: mouse back/forward buttons and Alt+←/Alt+→.
use crate::sidebar::Page;

/// Enough to go back through a long session without growing forever.
const MAX: usize = 50;

#[derive(Default)]
pub struct History {
    back: Vec<Page>,
    forward: Vec<Page>,
}

impl History {
    /// Call when the user opens a page normally (sidebar click, link). Clears the forward stack,
    /// like a browser does after you go somewhere new.
    pub fn visited(&mut self, from: Page) {
        self.back.push(from);
        if self.back.len() > MAX {
            self.back.remove(0);
        }
        self.forward.clear();
    }

    pub fn back(&mut self, current: Page) -> Option<Page> {
        let to = self.back.pop()?;
        self.forward.push(current);
        Some(to)
    }

    pub fn forward(&mut self, current: Page) -> Option<Page> {
        let to = self.forward.pop()?;
        self.back.push(current);
        Some(to)
    }

    /// Handles the mouse back/forward buttons and Alt+←/→. Returns the page to show, if any.
    pub fn handle_input(&mut self, ctx: &egui::Context, current: &Page) -> Option<Page> {
        let (back, fwd) = ctx.input(|i| {
            let alt = i.modifiers.alt;
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1) || (alt && i.key_pressed(egui::Key::ArrowLeft)),
                i.pointer.button_pressed(egui::PointerButton::Extra2) || (alt && i.key_pressed(egui::Key::ArrowRight)),
            )
        });
        if back {
            self.back(current.clone())
        } else if fwd {
            self.forward(current.clone())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Overview → CPU → Memory, back to CPU, then open Settings: "forward" must not return Memory.
    #[test]
    fn back_then_new_page_drops_forward_history() {
        let mut h = History::default();
        h.visited(Page::Overview);
        h.visited(Page::Cpu);
        assert_eq!(h.back(Page::Memory), Some(Page::Cpu));
        h.visited(Page::Cpu);
        assert_eq!(h.forward(Page::Settings), None);
        assert_eq!(h.back(Page::Settings), Some(Page::Cpu));
        assert_eq!(h.back(Page::Cpu), Some(Page::Overview));
        assert_eq!(h.forward(Page::Overview), Some(Page::Cpu));
    }
}
