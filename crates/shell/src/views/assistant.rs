//! The Macha face and the conversation panel.
use crate::state::*;
use crate::ui::*;
use smooth_compose::Bitmap;
use smooth_core::assistant::Mood;
use smooth_core::color::{rgb, Color};
use smooth_core::date::{clock, minutes, Date};
use smooth_core::i18n::tr;
use smooth_core::rect;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const DEFAULT: &str = include_str!("../../../../assistant/character/moods.json");

thread_local! {
    static FACES: RefCell<HashMap<Mood, Rc<Bitmap>>> = RefCell::new(HashMap::new());
    static MAPPING: serde_json::Value = {
        let file = smooth_platform::assistant::folder().map(|p| p.join("character").join("moods.json"));
        file.and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| serde_json::from_str(DEFAULT).unwrap())
    };
}

fn key(m: Mood) -> &'static str {
    match m {
        Mood::Idle => "idle",
        Mood::Listening => "surprised",
        Mood::Thinking => "thinking",
        Mood::Searching => "searching",
        Mood::Working => "working",
        Mood::Speaking => "speaking",
        Mood::Approval => "approval",
        Mood::Question => "question",
        Mood::Error => "error",
        Mood::Finished => "finished",
        Mood::Ratelimit => "ratelimit",
        Mood::Sleeping => "sleeping",
        Mood::Dizzy => "dizzy",
        Mood::Love => "love",
        Mood::Proud => "proud",
        Mood::Wink => "wink",
        Mood::Yawn => "yawn",
        Mood::Happy => "happy",
        Mood::Annoyed => "annoyed",
    }
}

fn face(m: Mood) -> Rc<Bitmap> {
    FACES.with(|faces| {
        let mut faces = faces.borrow_mut();
        faces
            .entry(m)
            .or_insert_with(|| {
                MAPPING.with(|mapping| {
                    let cfg = &mapping["moods"][key(m)];
                    if cfg.is_null() {
                        return Bitmap::new(1, 1, vec![0; 4]);
                    }
                    if let Some(name) = cfg["image"].as_str() {
                        let path = std::path::Path::new(name);
                        if path.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
                            if let Some(dir) = smooth_platform::assistant::folder() {
                                if let Ok(image) = smooth_platform::image::load(&dir.join("character").join(path).to_string_lossy(), 256) {
                                    return Bitmap::new(image.w, image.h, image.bgra);
                                }
                            }
                        }
                        return Bitmap::new(1, 1, vec![0; 4]);
                    }
                    let color = cfg["color"].as_str().and_then(Color::parse).unwrap_or(rgb(0xe6e9ee));
                    let tint = cfg["tint"].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) as f32;
                    let eye = cfg["eye"].as_str().unwrap_or("pill");
                    let badge = cfg["badge"].as_str().unwrap_or("");
                    let mut pixels = Vec::with_capacity(96 * 96 * 4);
                    for y in 0..96 {
                        for x in 0..96 {
                            let mut sum = [0.0f32; 4];
                            for sy in [0.25, 0.75] {
                                for sx in [0.25, 0.75] {
                                    let px = (x as f32 + sx - 48.0) / 28.8;
                                    let py = (y as f32 + sy - 50.9) / 28.8;
                                    let inside = (px / 1.14).abs().powf(2.7) + (py / 0.88).abs().powf(2.7) <= 1.0;
                                    let mut c = if inside {
                                        let t = ((py + 0.88) / 1.76).clamp(0.0, 1.0);
                                        let base = rgb(0xededef).mix(rgb(0xc4c5ca), t);
                                        let base = base.mix(color, 0.72 * tint * t);
                                        let light = (1.0 - ((px - 0.39).hypot(py + 0.40) / 0.42)).clamp(0.0, 1.0);
                                        base.mix(Color::WHITE, 0.55 * light)
                                    } else {
                                        Color::BLACK
                                    };
                                    let mut alpha = if inside { 1.0 } else { 0.0 };
                                    for side in [-1.0f32, 1.0] {
                                        let ex = (px - side * 0.36) / 0.94;
                                        let ey = py - 0.105;
                                        let wide = if eye == "wide" { 1.16 } else { 1.0 };
                                        let w = 0.125 * wide;
                                        let h = match eye {
                                            "dot" => 0.125,
                                            "flat" | "tired" | "closed" => 0.045,
                                            "wink" if side > 0.0 => 0.025,
                                            _ => 0.135 * wide,
                                        };
                                        let mark = match eye {
                                            "heart" => {
                                                let a = ex / 0.15;
                                                let b = -ey / 0.15;
                                                (a * a + b * b - 1.0).powi(3) - a * a * b * b * b <= 0.0
                                            }
                                            "star" => ex.abs() / 0.15 + ey.abs() / 0.15 < 1.0,
                                            "happy" => ex.abs() < w && (ey + 0.06 - 4.0 * ex * ex).abs() < 0.035,
                                            "spiral" => {
                                                let r = ex.hypot(ey);
                                                r < 0.15 && ((ey.atan2(ex) + r * 90.0).sin()).abs() < 0.55
                                            }
                                            _ => (ex.abs() / w).powi(3) + (ey.abs() / h).powi(3) < 1.0,
                                        };
                                        if inside && mark {
                                            c = rgb(0x1a1412);
                                            alpha = 1.0;
                                        }
                                    }
                                    if !badge.is_empty() {
                                        let bx = px - 1.02;
                                        let by = py + 0.78;
                                        let dot = match badge {
                                            "dots" => [-0.17f32, 0.0, 0.17].iter().any(|v| (bx - v).hypot(by) < 0.065),
                                            "bang" => bx.abs() < 0.045 && by.abs() < 0.18,
                                            "question" => (bx.hypot(by) - 0.1).abs() < 0.035 || bx.abs() < 0.035 && (0.1..0.2).contains(&by),
                                            _ => bx.hypot(by) < 0.09,
                                        };
                                        if dot {
                                            c = color;
                                            alpha = 1.0;
                                        }
                                    }
                                    sum[0] += c.b * alpha;
                                    sum[1] += c.g * alpha;
                                    sum[2] += c.r * alpha;
                                    sum[3] += alpha;
                                }
                            }
                            pixels.extend(sum.map(|v| (v * 63.75).round().clamp(0.0, 255.0) as u8));
                        }
                    }
                    Bitmap::new(96, 96, pixels)
                })
            })
            .clone()
    })
}

pub fn character(ui: &mut Ui, r: smooth_core::Rect, mood: Mood) {
    ui.p.image_fit(&face(mood), r, 1.0);
}

pub fn size(ctx: Ctx) -> (f32, f32) {
    (620.0f32.min(ctx.w - 24.0), 490.0f32.min(ctx.h - 90.0))
}

pub fn draw(ui: &mut Ui) {
    let mut a = ui.p.area().inset(18.0, 18.0);
    let top = a.cut_top(44.0);
    character(ui, rect(top.x, top.y, 44.0, 44.0), ui.st.assistant_mood);
    ui.text(tr("Assistant history"), rect(top.x + 54.0, top.y, top.w * 0.42, 44.0), 19.0, 600, ui.c.text);
    let button = rect(top.right() - 125.0, top.y + 6.0, 125.0, 32.0);
    if ui.st.assistant_confirm {
        ui.button(button, None, tr("Confirm clear"), Kind::Normal, Act::AssistantClear);
        ui.button(rect(button.x - 82.0, button.y, 76.0, 32.0), None, tr("Cancel"), Kind::Normal, Act::AssistantConfirm(false));
    } else if !ui.st.assistant_history.turns.is_empty() {
        ui.button(button, None, tr("Clear history"), Kind::Normal, Act::AssistantConfirm(true));
    }
    a.cut_top(12.0);
    if ui.st.assistant_history.turns.is_empty() {
        ui.empty(a, g::MIC, tr("Nothing here yet"), tr("Your voice conversations will appear here."));
    } else {
        ui.out.body = Some((a, 0.0));
        let height = history_height(ui, a.w);
        ui.out.body = Some((a, height));
    }
}

fn history_height(ui: &Ui, width: f32) -> f32 {
    let mut last = None;
    let mut height = 0.0;
    for turn in ui.st.assistant_history.turns.iter().rev() {
        let day = Date::of(turn.at);
        if last != Some(day) {
            height += 32.0;
            last = Some(day);
        }
        height += 36.0;
        for value in [&turn.user, &turn.reply] {
            if !value.is_empty() {
                height += 32.0 + ui.p.height(value, 14.0, 400, width - 24.0).max(20.0);
            }
        }
    }
    height
}

pub fn body(ui: &mut Ui) {
    let a = ui.p.area();
    let mut y = 0.0;
    let mut last = None;
    for turn in ui.st.assistant_history.turns.iter().rev() {
        let day = Date::of(turn.at);
        if last != Some(day) {
            ui.text(&day.key(), rect(a.x, a.y + y, a.w, 28.0), 13.0, 600, ui.c.dim);
            y += 32.0;
            last = Some(day);
        }
        let time = clock(minutes(turn.at), true);
        ui.text(&time, rect(a.x, a.y + y, a.w, 22.0), 11.5, 400, ui.c.faint);
        y += 24.0;
        for (label, value) in [(tr("You"), &turn.user), (tr("Assistant"), &turn.reply)] {
            if value.is_empty() {
                continue;
            }
            let h = ui.p.height(value, 14.0, 400, a.w - 24.0).max(20.0);
            ui.text(label, rect(a.x + 8.0, a.y + y, a.w - 16.0, 20.0), 12.0, 600, ui.c.dim);
            y += 22.0;
            ui.para(value, rect(a.x + 8.0, a.y + y, a.w - 16.0, h), 14.0, ui.c.text);
            y += h + 10.0;
        }
        y += 12.0;
    }
    ui.out.body = Some((a, y));
}
