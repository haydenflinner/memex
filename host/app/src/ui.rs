//! GPUI Kit chrome around the paint-core canvas.
//!
//! `paint-core` still paints. This module is the widget toolkit: color picker,
//! sliders, layer list, buttons. The canvas is a GPU readback shown as an image.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::{Assets, IconName};
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
    h_flex,
    input::{Editor, EditorState, InputEvent, TabSize},
    scroll::ScrollableElement as _,
    slider::{Slider, SliderEvent, SliderState},
    switch::Switch,
    theme::Theme,
    v_flex, ActiveTheme, Disableable as _, Root, Sizable as _, StyledExt as _,
};
use gpui_kit::{
    canvas, div, img, prelude::FluentBuilder as _, px, rgb, AppContext as _, Bounds, Context,
    FocusHandle, Image, ImageFormat, InteractiveElement as _, IntoElement, KeyBinding,
    ParentElement as _, Pixels, Render, RenderImage, Rgba, StatefulInteractiveElement as _,
    Styled as _, Window, WindowOptions,
};

use crate::tools::{self, BRUSHES};
use crate::Host;
use literate_page::{Page, Pen};

gpui_kit::actions!(type_scale, [TypeBigger, TypeSmaller, TypeReset]);
gpui_kit::actions!(checkpoint_cmds, [TakeCheckpoint]);

pub fn run() {
    let save_path = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("page.loro"));
    let page = if save_path.exists() {
        Page::load_file(&save_path).expect("load page")
    } else {
        Page::new().expect("new page")
    };

    let app = gpui_kit::application().with_assets(Assets);
    app.run(move |cx| {
        gpui_kit::init(cx);
        cx.bind_keys([
            KeyBinding::new("cmd-=", TypeBigger, None),
            KeyBinding::new("cmd-+", TypeBigger, None),
            KeyBinding::new("ctrl-=", TypeBigger, None),
            KeyBinding::new("ctrl-+", TypeBigger, None),
            KeyBinding::new("cmd--", TypeSmaller, None),
            KeyBinding::new("ctrl--", TypeSmaller, None),
            KeyBinding::new("cmd-0", TypeReset, None),
            KeyBinding::new("ctrl-0", TypeReset, None),
            KeyBinding::new("cmd-k", TakeCheckpoint, None),
            KeyBinding::new("ctrl-k", TakeCheckpoint, None),
        ]);
        cx.activate(true);
        let page = page;
        let save_path = save_path;
        cx.spawn(async move |cx| {
            cx.open_window(WindowOptions::default(), |window, cx| {
                let view = cx.new(|cx| Workspace::new(page, save_path, window, cx));
                cx.new(|cx| Root::new(view, window, cx).bg(cx.theme().background))
            })
            .expect("window");
        })
        .detach();
    });
}

struct Workspace {
    host: Host,
    color: gpui_kit::Entity<ColorPickerState>,
    size: gpui_kit::Entity<SliderState>,
    type_size: gpui_kit::Entity<SliderState>,
    editor: gpui_kit::Entity<EditorState>,
    editor_rev: u64,
    frame: Option<Arc<RenderImage>>,
    frame_size: (u32, u32),
    last_rgba: Vec<u8>,
    last_tick: Instant,
    /// Content-box bounds of the canvas element, captured each prepaint.
    canvas_bounds: Rc<RefCell<Bounds<Pixels>>>,
    focus: FocusHandle,
}

impl Workspace {
    fn new(
        page: Page,
        save_path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let src = page.source().unwrap_or_default();
        let mut host = Host::new(page, save_path, None);
        host.boot_headless();
        apply_type_theme(host.ui_type_scale(), cx);
        let type_pct = (host.ui_type_scale() * 100.0).round();
        let (cw, _) = host.ui_canvas_size();

        let start = tools::PALETTE[0].0;
        let color = cx.new(|cx| {
            let mut state = ColorPickerState::new(window, cx);
            state.set_value(rgba_to_hsla(start), window, cx);
            state
        });
        let size = cx.new(|_| {
            SliderState::new()
                .min(3.)
                .max(70.)
                .step(1.)
                .default_value(12.)
        });
        let type_size = cx.new(|_| {
            SliderState::new()
                .min(80.)
                .max(200.)
                .step(5.)
                .default_value(type_pct)
        });
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("text")
                .line_number(true)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
                .default_value(src)
        });

        cx.subscribe(&color, |this, _, ev: &ColorPickerEvent, cx| {
            if let ColorPickerEvent::Change(Some(hsla)) = ev {
                this.host.ui_set_color(hsla_to_rgba(*hsla));
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&size, |this, slider, _: &SliderEvent, cx| {
            let px = slider.read(cx).value().start() as i32;
            this.host.ui_set_size_px(px);
            cx.notify();
        })
        .detach();
        cx.subscribe(&type_size, |this, slider, _: &SliderEvent, cx| {
            let pct = slider.read(cx).value().start();
            this.host.ui_set_type_scale(pct / 100.0);
            apply_type_theme(this.host.ui_type_scale(), cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(&editor, |this, editor, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let text = editor.read(cx).value().to_string();
                this.host.ui_replace_source(&text);
                this.editor_rev = this.host.ui_source_rev();
            }
        })
        .detach();

        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            this.update(cx, |this, cx| {
                if this.pump_frame() {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();

        let _ = cw;
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Self {
            host,
            color,
            size,
            type_size,
            editor,
            editor_rev: 0,
            frame: None,
            frame_size: (0, 0),
            last_rgba: Vec::new(),
            last_tick: Instant::now(),
            canvas_bounds: Rc::new(RefCell::new(Bounds::default())),
            focus,
        }
    }

    /// Returns true when a changed frame arrived (worth a repaint).
    fn pump_frame(&mut self) -> bool {
        subsecond::call(|| self.pump_frame_body())
    }

    // Fixed signature (`bool`) so Subsecond patches stay ABI-safe.
    fn pump_frame_body(&mut self) -> bool {
        if self.last_tick.elapsed() < Duration::from_millis(16) {
            return false;
        }
        self.last_tick = Instant::now();
        let Some((w, h, rgba)) = self.host.ui_frame() else {
            return false;
        };
        if rgba == self.last_rgba {
            return false;
        }
        // GPUI sprites are BGRA; a channel swap beats a PNG round-trip.
        let mut bgra = rgba.clone();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let Some(img) = image::RgbaImage::from_raw(w, h, bgra) else {
            return false;
        };
        self.frame = Some(Arc::new(RenderImage::new(vec![image::Frame::new(img)])));
        self.frame_size = (w, h);
        self.last_rgba = rgba;
        true
    }

    /// Window position → canvas pixel. The `img` element contain-fits the
    /// frame inside `canvas_bounds` (device px count treated as logical
    /// px, centered), so map through that rect.
    fn canvas_xy(&self, pos: gpui_kit::Point<gpui_kit::Pixels>) -> (f64, f64) {
        let b = *self.canvas_bounds.borrow();
        let Some((ox, oy, fit)) = contain_fit(
            f32::from(b.origin.x) as f64,
            f32::from(b.origin.y) as f64,
            f32::from(b.size.width) as f64,
            f32::from(b.size.height) as f64,
            self.frame_size.0 as f64,
            self.frame_size.1 as f64,
        ) else {
            return (-1.0e9, -1.0e9);
        };
        (
            (f32::from(pos.x) as f64 - ox) / fit,
            (f32::from(pos.y) as f64 - oy) / fit,
        )
    }

    fn bump_type(&mut self, dir: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.host.ui_bump_type(dir);
        self.sync_type_chrome(window, cx);
    }

    fn sync_type_chrome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scale = self.host.ui_type_scale();
        apply_type_theme(scale, cx);
        let pct = (scale * 100.0).round();
        self.type_size
            .update(cx, |s, cx| s.set_value(pct, window, cx));
        cx.notify();
    }

    fn on_type_bigger(&mut self, _: &TypeBigger, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_type(1, window, cx);
    }

    fn on_type_smaller(&mut self, _: &TypeSmaller, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_type(-1, window, cx);
    }

    fn on_type_reset(&mut self, _: &TypeReset, window: &mut Window, cx: &mut Context<Self>) {
        self.bump_type(0, window, cx);
    }

    fn on_take_checkpoint(&mut self, _: &TakeCheckpoint, _: &mut Window, cx: &mut Context<Self>) {
        self.host.ui_checkpoint();
        cx.notify();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Hot-point for `dx serve --hotpatch`: the whole element tree below
        // this call (and its event closures, on next render) patches live.
        subsecond::call(|| self.render_body(window, cx))
    }
}

impl Workspace {
    // Returns `AnyElement`, not `impl IntoElement`: the concrete return type is
    // part of the patched function's ABI, and an opaque type would change with
    // every structural UI edit, memory corruption under a hot patch.
    fn render_body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if self.host.ui_source_rev() != self.editor_rev {
            let src = self.host.ui_source();
            self.editor.update(cx, |state, cx| {
                state.set_value(src, window, cx);
            });
            self.editor_rev = self.host.ui_source_rev();
        }
        let theme = cx.theme();
        let layers = self.host.ui_layer_rows();
        let checkpoints = self.host.ui_checkpoints();
        let status = self.host.ui_status();
        let badge = self.host.ui_badge();
        let erase = self.host.ui_erase();
        let moving = self.host.ui_moving();
        let recting = self.host.ui_recting();
        let texting = self.host.ui_texting();
        let lined = self.host.ui_lined();
        let brush = self.host.ui_brush();
        let pen = self.host.ui_pen();
        let ocr_pending = self.host.ui_ocr_pending();
        let ocr_text = ocr_pending.then(|| self.host.ui_ocr_text());
        let frame = self.frame.clone();
        let previews = self.host.ui_brush_previews();
        let (live_dab, live_stroke) = self.host.ui_live_brush();

        let type_pct = (self.host.ui_type_scale() * 100.0).round() as i32;
        let type_scale = self.host.ui_type_scale();
        let editor_h = 220.0 * type_scale.max(1.0);

        h_flex()
            .id("workspace")
            .size_full()
            .bg(theme.background)
            .track_focus(&self.focus)
            // Capture phase: a live canvas-text edit eats keystrokes before
            // they can reach the source editor below.
            .capture_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, _window, cx| {
                    if this
                        .host
                        .ui_text_key(&ev.keystroke.key, ev.keystroke.key_char.as_deref())
                    {
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(Self::on_type_bigger))
            .on_action(cx.listener(Self::on_type_smaller))
            .on_action(cx.listener(Self::on_type_reset))
            .on_action(cx.listener(Self::on_take_checkpoint))
            .child(
                v_flex()
                    .w(px(280.))
                    .h_full()
                    .p_2()
                    .gap_2()
                    .border_r_1()
                    .border_color(theme.border)
                    .bg(theme.sidebar)
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_bold()
                                    .text_color(theme.foreground)
                                    .child("Paint"),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        Button::new("undo")
                                            .icon(IconName::Undo2)
                                            .tooltip("Undo")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_undo();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("redo")
                                            .icon(IconName::Redo2)
                                            .tooltip("Redo")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_redo();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("save")
                                            .icon(IconName::Save)
                                            .tooltip("Save")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_save();
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        section(theme, "Tools")
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        Button::new("tool-paint")
                                            .icon(IconName::PenTool)
                                            .tooltip("Brush")
                                            .small()
                                            .when(!moving && !recting && !texting, |b| b.primary())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if this.host.ui_moving() {
                                                    this.host.ui_toggle_move();
                                                }
                                                if this.host.ui_recting() {
                                                    this.host.ui_toggle_rect();
                                                }
                                                if this.host.ui_texting() {
                                                    this.host.ui_toggle_text();
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("tool-move")
                                            .icon(IconName::Move)
                                            .tooltip("Move / resize")
                                            .small()
                                            .when(moving, |b| b.primary())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_toggle_move();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("tool-rect")
                                            .icon(IconName::Square)
                                            .tooltip("Rectangle")
                                            .small()
                                            .when(recting, |b| b.primary())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_toggle_rect();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("tool-text")
                                            .icon(IconName::Type)
                                            .tooltip("Text — click the canvas, type, Enter commits")
                                            .small()
                                            .when(texting, |b| b.primary())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_toggle_text();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("erase")
                                            .icon(IconName::Eraser)
                                            .tooltip("Eraser")
                                            .small()
                                            .when(erase, |b| b.primary())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.host.ui_set_erase(!erase);
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        Button::new("pen-comment")
                                            .icon(IconName::MessageSquare)
                                            .tooltip("Comment ink")
                                            .small()
                                            .when(pen == Pen::Comment, |b| b.primary())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_set_pen(Pen::Comment);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("pen-code")
                                            .icon(IconName::Code)
                                            .tooltip("Code ink — readable")
                                            .small()
                                            .when(pen == Pen::Code, |b| b.primary())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_set_pen(Pen::Code);
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                Switch::new("lined")
                                    .label("Lined paper")
                                    .checked(lined)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.host.ui_toggle_lined();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        section(theme, "Color")
                            .child(ColorPicker::new(&self.color).label("Color").large())
                            .child(h_flex().gap_1().flex_wrap().children(
                                tools::PALETTE.iter().enumerate().map(|(i, (rgba, _name))| {
                                    let selected = *rgba == self.host.ui_color();
                                    div()
                                        .id(("swatch", i as u64))
                                        .w(px(22.))
                                        .h(px(22.))
                                        .rounded_sm()
                                        .bg(Rgba {
                                            r: rgba[0],
                                            g: rgba[1],
                                            b: rgba[2],
                                            a: rgba[3],
                                        })
                                        .border_1()
                                        .border_color(if selected {
                                            theme.foreground
                                        } else {
                                            theme.border
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let c = this.host.ui_pick_swatch(i);
                                            // Keep the big picker
                                            // chip honest, a swatch
                                            // click changes it too.
                                            this.color.update(cx, |s, cx| {
                                                s.set_value(rgba_to_hsla(c), window, cx);
                                            });
                                            cx.notify();
                                        }))
                                }),
                            )),
                    )
                    .child(
                        section(theme, "Brush")
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child("Size")
                                    .child(Slider::new(&self.size).w(px(140.)).bg(theme.primary)),
                            )
                            .child(live_brush_strip(&live_dab, &live_stroke))
                            .child(v_flex().gap_1().children(BRUSHES.iter().enumerate().map(
                                |(i, name)| {
                                    let selected = i == brush;
                                    let dab = previews.get(i).and_then(|p| png_img(&p.dab));
                                    // The whole chip, dab thumbnail included,
                                    // is the click target.
                                    div()
                                        .id(("brush", i as u64))
                                        .cursor_pointer()
                                        .child(
                                            h_flex()
                                                .gap_2()
                                                .items_center()
                                                .p_1()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(if selected {
                                                    theme.primary
                                                } else {
                                                    theme.border
                                                })
                                                .when(selected, |el| el.bg(theme.list_active))
                                                .child(match dab {
                                                    Some(image) => img(image)
                                                        .w(px(36.))
                                                        .h(px(36.))
                                                        .into_any_element(),
                                                    None => div()
                                                        .w(px(36.))
                                                        .h(px(36.))
                                                        .bg(theme.muted)
                                                        .into_any_element(),
                                                })
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .text_color(theme.foreground)
                                                        .child(*name),
                                                ),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.host.ui_set_brush(i);
                                            cx.notify();
                                        }))
                                },
                            ))),
                    )
                    .child(
                        section(theme, "Layers")
                            .child(
                                v_flex()
                                    .gap_1()
                                    .children(layers.into_iter().enumerate().map(|(i, layer)| {
                                        let active = layer.active;
                                        let visible = layer.visible;
                                        let label = if layer.ink > 0 {
                                            format!("{}  ·{}", layer.name, layer.ink)
                                        } else {
                                            layer.name.clone()
                                        };
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(
                                                Button::new(("layer-vis", i as u64))
                                                    .icon(if visible {
                                                        IconName::Eye
                                                    } else {
                                                        IconName::EyeOff
                                                    })
                                                    .tooltip(if visible {
                                                        "Hide layer"
                                                    } else {
                                                        "Show layer"
                                                    })
                                                    .small()
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.host
                                                                .ui_set_layer_visible(i, !visible);
                                                            cx.notify();
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new(("layer", i as u64))
                                                    .label(label)
                                                    .when(active, |b| b.primary())
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            this.host.ui_select_layer(i);
                                                            cx.notify();
                                                        },
                                                    )),
                                            )
                                    })),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        Button::new("layer-new")
                                            .icon(IconName::Plus)
                                            .tooltip("New layer")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_add_layer();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("layer-next")
                                            .icon(IconName::RefreshCcw)
                                            .tooltip("Next layer")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_cycle_layer(1);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("mask")
                                            .icon(IconName::Blend)
                                            .tooltip("Mask mode")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_toggle_mask();
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        section(theme, "Source")
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        Button::new("type")
                                            .icon(IconName::SquarePen)
                                            .tooltip("Edit source")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_toggle_type();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("run")
                                            .icon(IconName::Play)
                                            .tooltip("Run checks")
                                            .small()
                                            .primary()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_run();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("ocr")
                                            .icon(IconName::ScanText)
                                            .tooltip("Read ink")
                                            .small()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_recognize();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("ocr-accept")
                                            .icon(IconName::Check)
                                            .tooltip("Accept read into source")
                                            .small()
                                            .when(!ocr_pending, |b| b.disabled(true))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_accept_ocr();
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("ocr-discard")
                                            .icon(IconName::X)
                                            .tooltip("Discard read")
                                            .small()
                                            .when(!ocr_pending, |b| b.disabled(true))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.host.ui_discard_ocr();
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child("Type")
                                    .child(
                                        Slider::new(&self.type_size).w(px(140.)).bg(theme.primary),
                                    )
                                    .child(format!("{type_pct}%")),
                            ),
                    )
                    .when_some(ocr_text, |el, text| {
                        el.child(
                            v_flex()
                                .gap_1()
                                .p_2()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.background)
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child("read — Accept splices into source"),
                                )
                                .child(div().text_base().text_color(theme.foreground).child(text)),
                        )
                    })
                    .child(
                        section(theme, "Checkpoints")
                            .child(
                                Button::new("checkpoint")
                                    .icon(IconName::Camera)
                                    .label("Checkpoint")
                                    .tooltip("Snapshot this page")
                                    .small()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.host.ui_checkpoint();
                                        cx.notify();
                                    })),
                            )
                            .child(if checkpoints.is_empty() {
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("⌘K to snapshot this page")
                                    .into_any_element()
                            } else {
                                v_flex()
                                    .gap_2()
                                    .children(checkpoints.into_iter().enumerate().map(
                                        |(i, row)| {
                                            let hash = row.hash.clone();
                                            let restore = hash.clone();
                                            v_flex()
                                                .id(("checkpoint", i as u64))
                                                .gap_1()
                                                .p_1()
                                                .border_1()
                                                .border_color(theme.border)
                                                .rounded_md()
                                                .child(match png_img(&row.thumb) {
                                                    Some(image) => img(image)
                                                        .w(px(152.))
                                                        .h(px(95.))
                                                        .into_any_element(),
                                                    None => div()
                                                        .w(px(152.))
                                                        .h(px(72.))
                                                        .bg(theme.muted)
                                                        .into_any_element(),
                                                })
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .text_color(theme.foreground)
                                                        .child(format!(
                                                            "{}  {}",
                                                            row.short, row.when
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .text_base()
                                                        .text_color(theme.muted_foreground)
                                                        .child(row.title),
                                                )
                                                .child(
                                                    Button::new(("restore-cp", i as u64))
                                                        .label("Restore")
                                                        .small()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.host.ui_restore_checkpoint(
                                                                    &restore,
                                                                );
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                                .on_mouse_down(
                                                    gpui_kit::MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.host.ui_restore_checkpoint(&hash);
                                                        cx.notify();
                                                    }),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(badge),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(status),
                    )
                    .overflow_y_scrollbar(),
            )
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .child(
                        div()
                            .id("paint-canvas")
                            .flex_1()
                            .p_3()
                            .bg(rgb(0x12100e))
                            .cursor_crosshair()
                            .on_mouse_down(
                                gpui_kit::MouseButton::Left,
                                cx.listener(|this, ev: &gpui_kit::MouseDownEvent, window, cx| {
                                    let (x, y) = this.canvas_xy(ev.position);
                                    this.host.ui_pointer_down(x, y);
                                    // A text edit routes keystrokes through
                                    // the workspace, pull focus off the
                                    // source editor so they arrive here.
                                    if this.host.ui_text_editing() {
                                        this.focus.focus(window, cx);
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_mouse_down(
                                gpui_kit::MouseButton::Middle,
                                cx.listener(|this, ev: &gpui_kit::MouseDownEvent, _, cx| {
                                    let (x, y) = this.canvas_xy(ev.position);
                                    this.host.ui_middle_down(x, y);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                |this, ev: &gpui_kit::MouseMoveEvent, _, cx| {
                                    let (x, y) = this.canvas_xy(ev.position);
                                    this.host.ui_pointer_move(x, y);
                                    cx.notify();
                                },
                            ))
                            .on_mouse_up(
                                gpui_kit::MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.host.ui_pointer_up();
                                    cx.notify();
                                }),
                            )
                            .on_mouse_up(
                                gpui_kit::MouseButton::Middle,
                                cx.listener(|this, _, _, cx| {
                                    this.host.ui_middle_up();
                                    cx.notify();
                                }),
                            )
                            .on_scroll_wheel(cx.listener(
                                |this, ev: &gpui_kit::ScrollWheelEvent, window, cx| {
                                    let (x, y) = this.canvas_xy(ev.position);
                                    let dy =
                                        f32::from(ev.delta.pixel_delta(window.line_height()).y);
                                    this.host.ui_zoom(x, y, dy);
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .relative()
                                    .child(match frame {
                                        Some(image) => img(image).size_full().into_any_element(),
                                        None => div()
                                            .flex_1()
                                            .items_center()
                                            .justify_center()
                                            .text_color(theme.muted_foreground)
                                            .child("compositing…")
                                            .into_any_element(),
                                    })
                                    .child(
                                        canvas(
                                            {
                                                let slot = self.canvas_bounds.clone();
                                                move |bounds, _, _| {
                                                    *slot.borrow_mut() = bounds;
                                                }
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full(),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .h(px(editor_h + 24.0))
                            .p_3()
                            .border_t_1()
                            .border_color(theme.border)
                            .child(
                                Editor::new(&self.editor)
                                    .text_size(px(16.0 * type_scale))
                                    .h(px(editor_h)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn apply_type_theme(scale: f32, cx: &mut gpui_kit::App) {
    Theme::update(cx, |theme| {
        theme.font_size = px(18.0 * scale);
        theme.mono_font_size = px(16.0 * scale);
    });
}

fn rgba_to_hsla(c: [f32; 4]) -> gpui_kit::Hsla {
    Rgba {
        r: c[0],
        g: c[1],
        b: c[2],
        a: c[3],
    }
    .into()
}

fn hsla_to_rgba(c: gpui_kit::Hsla) -> [f32; 4] {
    let c = Rgba::from(c);
    [c.r, c.g, c.b, c.a]
}

/// ObjectFit::Contain math: the rect a `fw`×`fh` image occupies inside a
/// `bw`×`bh` box at `(bx, by)`, returns `(origin_x, origin_y, px_per_pt)`.
fn contain_fit(bx: f64, by: f64, bw: f64, bh: f64, fw: f64, fh: f64) -> Option<(f64, f64, f64)> {
    if fw <= 0.0 || fh <= 0.0 || bw <= 0.0 || bh <= 0.0 {
        return None;
    }
    let fit = (bw / fw).min(bh / fh);
    Some((bx + (bw - fw * fit) / 2.0, by + (bh - fh * fit) / 2.0, fit))
}

fn png_img(png: &[u8]) -> Option<Arc<Image>> {
    if png.len() < 8 {
        return None;
    }
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())))
}

/// One detached control group: a titled card, so the sidebar reads as
/// separate clusters instead of one blended column.
fn section(theme: &Theme, title: &'static str) -> gpui_kit::Div {
    v_flex()
        .w_full()
        .gap_2()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(title),
        )
}

fn live_brush_strip(dab: &[u8], stroke: &[u8]) -> impl IntoElement {
    h_flex()
        .gap_1()
        .h(px(40.))
        .child(match png_img(dab) {
            Some(image) => img(image).w(px(40.)).h(px(40.)).into_any_element(),
            None => div().w(px(40.)).h(px(40.)).into_any_element(),
        })
        .child(match png_img(stroke) {
            Some(image) => img(image).h(px(40.)).flex_1().into_any_element(),
            None => div().flex_1().into_any_element(),
        })
}

#[cfg(test)]
mod tests {
    use super::contain_fit;

    #[test]
    fn contain_fit_letterboxes_and_centers() {
        // 1440x900 frame in a 1000x800 box → width limits: fit=1000/1440.
        let (ox, oy, fit) = contain_fit(50.0, 20.0, 1000.0, 800.0, 1440.0, 900.0).unwrap();
        assert!((fit - 1000.0 / 1440.0).abs() < 1e-9);
        assert!((ox - 50.0).abs() < 1e-9);
        let drawn_h = 900.0 * fit;
        assert!((oy - (20.0 + (800.0 - drawn_h) / 2.0)).abs() < 1e-9);
        // Top-left of the drawn image maps to canvas (0,0) and bottom-right
        // to (1440,900).
        let map = |px: f64, py: f64| ((px - ox) / fit, (py - oy) / fit);
        assert_eq!(map(ox, oy), (0.0, 0.0));
        let (x1, y1) = map(ox + 1440.0 * fit, oy + drawn_h);
        assert!((x1 - 1440.0).abs() < 1e-6);
        assert!((y1 - 900.0).abs() < 1e-6);
        // Width limits instead when the box is tall and narrow.
        let (_, _, fit) = contain_fit(0.0, 0.0, 500.0, 2000.0, 1440.0, 900.0).unwrap();
        assert!((fit - 500.0 / 1440.0).abs() < 1e-9);
        assert!(contain_fit(0.0, 0.0, 0.0, 100.0, 1440.0, 900.0).is_none());
    }
}
