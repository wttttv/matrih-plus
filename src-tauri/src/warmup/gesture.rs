pub(super) struct Gesture {
    pub points: Vec<[i32; 2]>,
    pub steps: i32,
    pub pause_ms: u64,
}

/// Builds one continuous swipe path for the Reels viewer.
pub(super) fn trajectory(width: i32, height: i32, unix_ms: u64, ratio_draw: u32) -> Gesture {
    with_ratio(width, height, unix_ms, ratio_draw, 0.6, false)
}

pub(super) fn with_ratio(
    width: i32,
    height: i32,
    unix_ms: u64,
    ratio_draw: u32,
    base: f32,
    down: bool,
) -> Gesture {
    let ratio = (base + (ratio_draw as f32 / 16777216.0 - 0.5) * 0.24).clamp(0.55, 0.85);
    build(width, height, unix_ms, ratio, down, 5)
}

pub(super) fn profile_settings_swipe(width: i32, height: i32, unix_ms: u64) -> Gesture {
    build(width, height, unix_ms, 0.50, false, 6)
}

fn build(
    width: i32,
    height: i32,
    unix_ms: u64,
    ratio: f32,
    down: bool,
    min_segments: i32,
) -> Gesture {
    let mut state = unix_ms as u32;
    let mut draw = || {
        state = state.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fffffff;
        (state % 1000) as f32 / 1000.0
    };
    let x = (width as f32 * 0.55) as i32 + ((draw() - 0.3) * 80.0) as i32;
    let offset = draw() * 0.08;
    let start_fraction = if down { 0.28 - offset } else { 0.72 + offset };
    let y = (start_fraction * height as f32) as i32;
    let end_y = ((if down {
        (start_fraction + ratio).min(0.82)
    } else {
        (start_fraction - ratio).max(0.18)
    }) * height as f32) as i32;
    let dx = ((draw() - 0.2) * 30.0) as i32;
    let dy = end_y - y;
    let segments = min_segments + (draw() * 2.0) as i32;
    let mut points = vec![[x, y]];
    for index in 1..segments {
        let t = index as f32 / segments as f32;
        let arc = t * (1.0 - t) * 4.0;
        let amplitude = draw();
        let (bend_x, bend_y) = if dx.abs() > dy.abs() {
            let delta = if dx > 0 {
                -(35.0 + amplitude * 20.0)
            } else {
                30.0 + amplitude * 15.0
            };
            (0, (delta * arc) as i32)
        } else {
            let (width, peak) = if dy > 0 {
                (60.0 + amplitude * 40.0, draw() * 0.4 + 0.3)
            } else {
                (50.0 + amplitude * 30.0, draw() * 0.3 + 0.4)
            };
            let fraction = if t > peak {
                (1.0 - t) / (1.0 - peak)
            } else {
                t / peak
            };
            ((width * fraction) as i32, 0)
        };
        let weight = arc.min(1.0);
        let jitter_weight = (arc + 0.2).min(1.0);
        let drift_x = (weight * (draw() * 4.0 + 8.0)) as i32;
        let drift_y = (weight * ((draw() - 0.5) * 5.0)) as i32;
        let jitter_x = (jitter_weight * (draw() - 0.5) * 10.0) as i32;
        let jitter_y = (jitter_weight * (draw() - 0.5) * 8.0) as i32;
        points.push([
            (x + (t * dx as f32) as i32 + bend_x + drift_x + jitter_x).clamp(50, 1030),
            (y + (t * dy as f32) as i32 + bend_y + drift_y + jitter_y).clamp(50, 1870),
        ]);
    }
    points.push([x + dx, end_y]);
    Gesture {
        points,
        steps: 15 + (draw() * 10.0) as i32,
        pause_ms: 300 + (draw() * 400.0) as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downward_profile_refresh_uses_original_screen_limits() {
        for (draw, y) in [(0, 1756), (0xffffff, 1843)] {
            let gesture = with_ratio(1080, 2248, 0, draw, 0.6, true);
            if draw == 0 {
                assert_eq!(
                    gesture.points,
                    [
                        [597, 520],
                        [643, 725],
                        [664, 934],
                        [684, 1139],
                        [657, 1346],
                        [641, 1550],
                        [614, 1756]
                    ]
                );
                assert_eq!((gesture.steps, gesture.pause_ms), (22, 602));
            }
            assert_eq!(gesture.points.first(), Some(&[597, 520]));
            assert_eq!(gesture.points.last(), Some(&[614, y]));
        }
    }
    #[derive(serde::Deserialize)]
    struct Vector {
        case: String,
        width: i32,
        height: i32,
        unix_ms: u64,
        random_u24: u32,
        post_success_pause_ms: u64,
        points: Vec<[i32; 2]>,
        steps: i32,
    }
    #[test]
    fn matches_worker_vectors() {
        let vectors: Vec<Vector> =
            serde_json::from_str(include_str!("swipe-vectors.json")).unwrap();
        for v in vectors {
            let gesture = trajectory(v.width, v.height, v.unix_ms, v.random_u24);
            assert_eq!(
                (gesture.points, gesture.steps, gesture.pause_ms),
                (v.points, v.steps, v.post_success_pause_ms),
                "{}",
                v.case
            );
        }
    }
}
