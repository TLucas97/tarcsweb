use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, ScrollHandle, Window, point, px,
};
use std::{cell::Cell, rc::Rc};

pub(super) struct TaskHeader {
    pub child: Option<AnyElement>,
    pub group_bottom: Rc<Cell<Pixels>>,
    pub scroll: ScrollHandle,
}

impl IntoElement for TaskHeader {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for TaskHeader {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = self
            .child
            .as_mut()
            .expect("task header requested layout before prepaint");
        (child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mask = window.content_mask();
        let top = self.scroll.bounds().top().max(mask.bounds.top());
        let room = (self.group_bottom.get() - bounds.bottom()).max(px(0.));
        let shift = (top - bounds.top()).clamp(px(0.), room);
        if shift > px(0.) {
            let child = self.child.take().expect("task header can be deferred once");
            let offset = window.element_offset() + point(px(0.), shift);
            window.defer_draw(child, offset, 0, Some(mask));
        } else if let Some(child) = &mut self.child {
            child.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}
