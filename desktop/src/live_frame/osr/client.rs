use super::*;
use image::{Frame as ImageFrame, RgbaImage};

wrap_client! {
    pub(super) struct Card { state: Arc<State>, opened: async_channel::Sender<Tab> }
    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(Paint::new(self.state.clone()))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(Life::new(self.state.clone(), self.opened.clone()))
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(Navigation::new(self.state.clone()))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(Load::new(self.state.clone()))
        }
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(Cursor::new(self.state.slot.clone()))
        }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(Menu::new())
        }
    }
}

wrap_life_span_handler! {
    struct Life { state: Arc<State>, opened: async_channel::Sender<Tab> }
    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let Some(browser) = browser else { return };
            let Some(host) = browser.host() else { return };
            let id = browser.identifier();
            if STARTED.get() != Some(true) || self.opened.is_closed() {
                host.close_browser(1);
                return;
            }
            let Some(observer) =
                host.add_dev_tools_message_observer(Some(&mut Bridge::new(self.state.clone())))
            else {
                host.close_browser(1);
                return;
            };
            TABS.with_borrow_mut(|tabs| {
                tabs.insert(
                    id,
                    Active {
                        host,
                        _observer: observer,
                    },
                )
            });
            let _ = self.opened.try_send(Tab {
                id,
                state: self.state.clone(),
            });
        }
        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                TABS.with_borrow_mut(|tabs| tabs.remove(&browser.identifier()));
            }
            PENDING.set(PENDING.get().saturating_sub(1));
            self.opened.close();
            self.state.slot.closed.store(true, Ordering::Release);
            let _ = self.state.slot.notify.try_send(());
        }
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _id: i32,
            _url: Option<&CefString>,
            _name: Option<&CefString>,
            _disposition: WindowOpenDisposition,
            _gesture: i32,
            _features: Option<&PopupFeatures>,
            _info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra: Option<&mut Option<DictionaryValue>>,
            _access: Option<&mut i32>,
        ) -> i32 {
            1
        }
    }
}

wrap_context_menu_handler! {
    struct Menu;
    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model {
                model.clear();
            }
        }
    }
}

wrap_request_handler! {
    struct Navigation { state: Arc<State> }
    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _gesture: i32,
            _redirect: i32,
        ) -> i32 {
            let (Some(frame), Some(request)) = (frame, request) else {
                return 1;
            };
            let url = CefString::from(&request.url()).to_string();
            let url = url.split('#').next().unwrap_or_default();
            if frame.is_main() == 0 {
                return i32::from(!matches!(url, "about:srcdoc" | "about:blank"));
            }
            let document = self.state.document.lock().unwrap();
            i32::from(url != *document && !(document.is_empty() && url == "about:blank"))
        }
    }
}

wrap_load_handler! {
    struct Load { state: Arc<State> }
    impl LoadHandler {
        fn on_load_end(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, _status: i32) {
            let Some(frame) = frame.filter(|frame| frame.is_main() != 0) else { return };
            let url = CefString::from(&frame.url()).to_string();
            if url == "about:blank" {
                let _ = self.state.blank.try_send(());
            } else if url == *self.state.document.lock().unwrap() {
                self.state.loaded.store(true, Ordering::Release);
                let _ = self.state.slot.notify.try_send(());
                if let Some(host) = browser.and_then(|b| b.host()) {
                    host.invalidate(PaintElementType::VIEW);
                }
            }
        }
    }
}

wrap_render_handler! {
    struct Paint { state: Arc<State> }
    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let ((w, h), _) = *self.state.viewport.lock().unwrap();
                rect.width = w.max(1.) as i32;
                rect.height = h.max(1.) as i32;
            }
        }
        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> i32 {
            let Some(info) = info else { return 0 };
            let ((w, h), scale) = *self.state.viewport.lock().unwrap();
            info.device_scale_factor = scale;
            info.rect = Rect {
                x: 0,
                y: 0,
                width: w as i32,
                height: h as i32,
            };
            info.available_rect = info.rect.clone();
            1
        }
        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            kind: PaintElementType,
            _dirty: Option<&[Rect]>,
            data: *const u8,
            w: i32,
            h: i32,
        ) {
            if kind != PaintElementType::VIEW || !self.state.loaded.load(Ordering::Acquire) {
                return;
            }
            // CEF lends a BGRA buffer for this callback. GPUI consumes the same byte order.
            let bgra = unsafe { std::slice::from_raw_parts(data, w as usize * h as usize * 4) };
            if let Some(frame) = RgbaImage::from_raw(w as u32, h as u32, bgra.to_vec()) {
                let image = Arc::new(gpui::RenderImage::new([ImageFrame::new(frame)]));
                *self.state.slot.frame.lock().unwrap() = Some((image, true));
                let _ = self.state.slot.notify.try_send(());
            }
        }
    }
}

wrap_display_handler! {
    struct Cursor { slot:Arc<Slot> }
    impl DisplayHandler {
        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: libc::c_ulong,
            kind: CursorType,
            _info: Option<&CursorInfo>,
        ) -> i32 {
            let css = match kind {
                CursorType::HAND => "pointer",
                CursorType::IBEAM => "text",
                CursorType::CROSS => "crosshair",
                CursorType::GRAB => "grab",
                CursorType::GRABBING => "grabbing",
                CursorType::NOTALLOWED => "not-allowed",
                CursorType::EASTWESTRESIZE => "ew-resize",
                CursorType::NORTHSOUTHRESIZE => "ns-resize",
                CursorType::COLUMNRESIZE => "col-resize",
                CursorType::ROWRESIZE => "row-resize",
                _ => "default",
            };
            *self.slot.cursor.lock().unwrap() = Some(css.into());
            let _ = self.slot.notify.try_send(());
            1
        }
    }
}

wrap_dev_tools_message_observer! {
    struct Bridge { state:Arc<State> }
    impl DevToolsMessageObserver {
        fn on_dev_tools_event(
            &self,
            _browser: Option<&mut Browser>,
            method: Option<&CefString>,
            params: Option<&[u8]>,
        ) {
            if method.is_some_and(|v| v.to_string() == "Runtime.bindingCalled")
                && let Ok(params) = serde_json::from_slice::<Value>(params.unwrap_or_default())
            {
                self.state.slot.binding(&params);
            }
        }
        fn on_dev_tools_method_result(
            &self,
            _browser: Option<&mut Browser>,
            id: i32,
            success: i32,
            result: Option<&[u8]>,
        ) {
            if let Some(tx) = self.state.replies.lock().unwrap().remove(&id) {
                let values = (success != 0).then(|| {
                    serde_json::from_slice::<Values>(result.unwrap_or_default()).unwrap_or_default()
                });
                let _ = tx.try_send(values);
            }
        }
    }
}
