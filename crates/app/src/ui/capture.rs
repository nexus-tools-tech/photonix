//! Record an element's layout origin during prepaint (menu dropdown alignment).
//!
//! `AnyElement::id()` is always `None`. Capture the inner element's id *before*
//! wrapping so GPUI sees a stable `("menu-top", idx)` on the outer wrapper.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct CapturedRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub struct CaptureLeft {
    slot: Rc<Cell<f32>>,
    id: Option<ElementId>,
    child: AnyElement,
}

impl CaptureLeft {
    pub fn new(slot: Rc<Cell<f32>>, child: impl IntoElement) -> Self {
        let element = child.into_element();
        let id = Element::id(&element);
        Self {
            slot,
            id,
            child: element.into_any_element(),
        }
    }
}

impl IntoElement for CaptureLeft {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CaptureLeft {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        <AnyElement as Element>::source_location(&self.child)
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        <AnyElement as Element>::request_layout(&mut self.child, id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.slot.set(f32::from(bounds.origin.x));
        <AnyElement as Element>::prepaint(
            &mut self.child,
            id,
            inspector_id,
            bounds,
            request_layout,
            window,
            cx,
        )
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        <AnyElement as Element>::paint(
            &mut self.child,
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        )
    }
}

pub struct CaptureRect {
    slot: Rc<Cell<CapturedRect>>,
    id: Option<ElementId>,
    child: AnyElement,
}

impl CaptureRect {
    pub fn new(slot: Rc<Cell<CapturedRect>>, child: impl IntoElement) -> Self {
        let element = child.into_element();
        let id = Element::id(&element);
        Self {
            slot,
            id,
            child: element.into_any_element(),
        }
    }
}

impl IntoElement for CaptureRect {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for CaptureRect {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        <AnyElement as Element>::source_location(&self.child)
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        <AnyElement as Element>::request_layout(&mut self.child, id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.slot.set(CapturedRect {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            w: f32::from(bounds.size.width),
            h: f32::from(bounds.size.height),
        });
        <AnyElement as Element>::prepaint(
            &mut self.child,
            id,
            inspector_id,
            bounds,
            request_layout,
            window,
            cx,
        )
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        <AnyElement as Element>::paint(
            &mut self.child,
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::div;
    use gpui::prelude::*;

    #[test]
    fn capture_left_forwards_inner_element_id() {
        let slot = Rc::new(Cell::new(0.));
        let cap = CaptureLeft::new(slot, div().id(("menu-top", 0usize)));
        assert!(
            Element::id(&cap).is_some(),
            "CaptureLeft must forward the child's ElementId; AnyElement::id() is always None"
        );
    }

    #[test]
    fn capture_left_without_id_stays_none() {
        let slot = Rc::new(Cell::new(0.));
        let cap = CaptureLeft::new(slot, div());
        assert!(Element::id(&cap).is_none());
    }

    #[test]
    fn capture_rect_forwards_inner_element_id() {
        let slot = Rc::new(Cell::new(CapturedRect::default()));
        let cap = CaptureRect::new(slot, div().id("chat-mode-dropdown"));
        assert!(Element::id(&cap).is_some());
    }
}
