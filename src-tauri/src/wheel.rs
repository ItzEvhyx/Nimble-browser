//! Scale real mouse notches once. Never replay a wheel stream to a site:
//! maps, carousels and custom controls must get one event per notch.
use gdk::prelude::DeviceExt;
use gtk::prelude::{GtkSettingsExt, WidgetExt};

pub(super) fn script() -> webkit2gtk::UserScript {
    use webkit2gtk::{UserContentInjectedFrames, UserScript, UserScriptInjectionTime};
    UserScript::for_world(
        include_str!("wheel.js"),
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::End,
        "nimble.wheel",
        &["https://*/*", "http://*/*"],
        &[],
    )
}

fn step_pixels(x: f64, y: f64) -> Option<f64> {
    // Preserve compositor scaling (1.5 units per notch on this desktop).
    // Fractional high-resolution wheel motion stays native.
    (x == 0.0 && y.is_finite() && y.abs() >= 1.0 && (y * 2.0).fract() == 0.0).then_some(y * 80.0)
}

fn mouse_step(event: &gdk::EventScroll) -> Option<f64> {
    use gdk::{ModifierType as M, ScrollDirection as D};
    if event.is_stop()
        || event.state().intersects(
            M::CONTROL_MASK | M::SHIFT_MASK | M::MOD1_MASK | M::SUPER_MASK | M::META_MASK,
        )
        || event.source_device()?.source() != gdk::InputSource::Mouse
    {
        return None;
    }
    match event.direction() {
        D::Up => Some(-80.0),
        D::Down => Some(80.0),
        D::Smooth => {
            let (x, y) = event.delta();
            step_pixels(x, y)
        }
        _ => None,
    }
}

pub(super) fn attach(view: &webkit2gtk::WebView) {
    let sending = std::cell::Cell::new(false);
    view.connect_event(move |view, event| {
        if sending.get() {
            return glib::Propagation::Proceed;
        }
        let Some(wheel) = event.downcast_ref::<gdk::EventScroll>() else {
            return glib::Propagation::Proceed;
        };
        let Some(pixels) = mouse_step(wheel) else {
            return glib::Propagation::Proceed;
        };
        if !WidgetExt::settings(view).is_some_and(|s| s.is_gtk_enable_animations()) {
            return glib::Propagation::Proceed;
        }
        // WebKitGTK's wheel unit is the same as GTK's scrollable page unit.
        let unit = (view.allocated_height().max(1) as f64)
            .powf(2.0 / 3.0)
            .floor();
        let mut scaled = wheel.clone();
        let raw = scaled.as_mut();
        raw.direction = gdk::ffi::GDK_SCROLL_SMOOTH;
        raw.delta_x = 0.0;
        raw.delta_y = pixels / unit;
        sending.set(true);
        view.event(&scaled);
        sending.set(false);
        glib::Propagation::Stop
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_vertical_notches_are_scaled() {
        assert_eq!(step_pixels(0.0, 1.5), Some(120.0));
        assert_eq!(step_pixels(0.0, -3.0), Some(-240.0));
        for pair in [
            (0.0, 0.0),
            (0.0, 0.5),
            (1.0, 1.5),
            (0.0, 1.25),
            (0.0, f64::NAN),
        ] {
            assert_eq!(step_pixels(pair.0, pair.1), None);
        }
    }
}
