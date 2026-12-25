use super::*;
use crate::capture;
use image::{Rgba, RgbaImage};

fn host() -> Host {
    Host {
        generation: 7,
        origin: [-1500, -90],
        size: [1284, 1092],
        monitor: [-1920, -120],
        work: [-1920, -90, 1920, 1170],
        scale: 1.5,
        center: [-1350, 60],
    }
}

fn frame() -> Frame {
    let orb = Shape(64.0, 64.0, 72.0, 72.0, 36.0);
    let card = Shape(38.0, 144.0, 340.0, 160.0, 22.0);
    Frame {
        generation: 7,
        frame: 12,
        orb,
        card: Some(card),
        visible: vec![orb, card],
        hit: vec![orb, card],
        drops: vec![orb],
    }
}

#[test]
fn maps_client_shapes_once_and_uses_ball_center_for_capture() {
    let h = host();
    let l = StageLayout::from_frame(h, frame()).unwrap();
    assert_eq!(l.center(), h.center);
    assert_eq!((l.orb.x, l.orb.y, l.orb.w, l.orb.h), (-1404, 6, 108, 108));
    assert!(l.drops[0].contains(-1350.0, 60.0));
    assert!(!l.drops[0].contains(-1404.0, 6.0)); // transparent corner
    assert!(l.hit[1].contains(-1200.0, 200.0));
    assert!(!l.drops.iter().any(|v| v.contains(-1200.0, 200.0)));
    assert!(!l.hit.iter().any(|v| v.contains(-858.0, 456.0))); // host center
    let edge = Shape(-0.25, 2.5, 10.5, 2.0, 3.0).map(h).unwrap();
    assert_eq!(
        (edge.rect.x, edge.rect.y, edge.rect.w, edge.rect.h),
        (-1501, -87, 17, 4)
    );
    assert_eq!(edge.radius, 2);
}

#[test]
fn rejects_late_frames_and_prior_hosts() {
    let h = host();
    let stage = Stage {
        host: h,
        layout: Some(StageLayout::from_frame(h, frame()).unwrap()),
        shown: true,
        grab: None,
        #[cfg(target_os = "macos")]
        ignore: None,
    };
    let mut next = frame();
    assert!(!stage.accepts(&next));
    next.frame -= 1;
    assert!(!stage.accepts(&next));
    next.frame += 2;
    assert!(stage.accepts(&next));
    next.generation -= 1;
    assert!(!stage.accepts(&next));
}

#[test]
fn invalid_frames_never_replace_a_good_region() {
    let mut f = frame();
    f.drops[0].4 = 0.0; // same bounds but includes transparent corners
    assert!(StageLayout::from_frame(host(), f).is_err());
    let mut f = frame();
    f.visible.pop();
    assert!(StageLayout::from_frame(host(), f).is_err());
    let mut f = frame();
    f.hit.clear();
    assert!(StageLayout::from_frame(host(), f).is_err());
    let mut f = frame();
    f.orb.0 = f64::NAN;
    assert!(StageLayout::from_frame(host(), f).is_err());
    let mut f = frame();
    f.orb.0 = 900.0;
    f.hit[0] = f.orb;
    f.visible[0] = f.orb;
    f.drops[0] = f.orb;
    assert!(StageLayout::from_frame(host(), f).is_err());
}

#[test]
fn moving_self_masks_only_the_union_of_two_probe_footprints() {
    let img = RgbaImage::from_pixel(640, 360, Rgba([180, 180, 180, 255]));
    let a = capture::signature(img.clone(), -640, 0, &[(-660, 30, 90, 75)]);
    let b = capture::signature(img, -640, 0, &[(-120, 180, 72, 72)]);
    assert_ne!(a.sig, b.sig);
    assert_ne!(a.mask, b.mask);
    for i in 0..a.sig.len() {
        assert!(a.mask[i] || b.mask[i] || a.sig[i] == b.sig[i]);
    }
    assert!(!a.mask[9 * 32 + 16] && !b.mask[9 * 32 + 16]);
}

#[test]
fn lens_observes_pixels_between_visible_shapes() {
    let a = RgbaImage::new(12, 4);
    let mut b = a.clone();
    let masks = [
        Rect {
            x: 0,
            y: 0,
            w: 4,
            h: 4,
        },
        Rect {
            x: 8,
            y: 0,
            w: 4,
            h: 4,
        },
    ];
    let white = Rgba([255; 4]);
    b.put_pixel(1, 1, white);
    b.put_pixel(9, 1, white);
    assert_eq!(
        capture::sig_outside(&a, masks),
        capture::sig_outside(&b, masks)
    );
    assert_eq!(capture::changed_outside(&a, &b, masks, 16), 0.0);
    b.put_pixel(6, 1, white);
    assert_ne!(
        capture::sig_outside(&a, masks),
        capture::sig_outside(&b, masks)
    );
    assert_eq!(capture::changed_outside(&a, &b, masks, 16), 1.0 / 16.0);
}
