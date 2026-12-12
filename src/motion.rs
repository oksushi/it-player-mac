// Display-only state. Tracker commands and channel levels always come straight
// from the replay engine. Only pixel positions and the bar lengths are eased.
use crate::player::Status;

#[derive(Default)]
pub struct Motion {
    previous: Option<(f64, u16, u16)>,
    scroll: f32,
    age: f32,
    meters: [[f32; 16]; 4],
}

impl Motion {
    pub fn pixels(&self) -> i32 {
        (self.scroll * 8.).round() as i32
    }

    pub fn level(&self, channel: usize) -> f32 {
        self.meters[channel / 16][channel % 16]
    }

    pub fn advance(&mut self, s: &Status, time: f64, fresh: bool) {
        let previous = self.previous.replace((time, s.order, s.row));
        let dt = previous.map_or(0., |(t, _, _)| (time - t).max(0.) as f32);
        let speed = s.speed.max(1) as f32;
        // CurrentTick counts down. Consecutive Axx commands can give adjacent
        // rows very different durations, even while tempo stays constant.
        let phase =
            (1. - (s.ticks_left as f32 - s.tick_phase as f32 / 65535.) / speed).clamp(0., 1.);
        let duration = 2.5 * speed / s.tempo.max(1) as f32;
        // If the pipe reader misses a refresh, coast briefly at the song's
        // rate. Never accumulate drift when the transport is stalled.
        self.age = if fresh {
            0.
        } else {
            (self.age + dt).min(0.040)
        };
        let tau = 0.026;
        // Compensate for the smoothing lag so the sounding row still crosses
        // the fixed playhead near its midpoint.
        let target = phase - 0.5 + (tau / duration).min(0.5) + self.age / duration;
        if let Some((_, order, row)) = previous
            && dt < 0.1
        {
            // Keep the previous sub-row position across ordinary order changes.
            // Snap on a seek, pattern loop or a long gap in presentation.
            let advanced = if order == s.order {
                s.row.checked_sub(row)
            } else {
                // The new pattern can be a different length from the old one.
                s.row.checked_add(1)
            };
            if let Some(rows @ 0..=3) = advanced {
                self.scroll -= f32::from(rows);
                // Spread late snapshots over several refreshes instead of
                // teleporting the strip. Fast songs can still progress at tempo.
                let max_step = dt * (1. / duration).max(34.);
                let step = (target - self.scroll) * (1. - (-dt / tau).exp());
                self.scroll += step.clamp(0., max_step);
            } else {
                self.scroll = phase - 0.5;
            }
        } else {
            self.scroll = phase - 0.5;
        }
        self.scroll = self.scroll.clamp(-2., 1.);
        let attack = 1. - (-dt / 0.012).exp();
        let release = 1. - (-dt / 0.105).exp();
        for (v, ch) in self.meters.iter_mut().flatten().zip(s.channel) {
            let level = ch.volume as f32;
            *v += (level - *v) * if level > *v { attack } else { release };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    fn alternating_row_speeds_scroll_through_pattern_boundary() {
        // Two four-tick rows then two two-tick rows, sampled in 512-frame
        // blocks. One row jump would move a full eight pixels.
        for hz in [60, 120] {
            let mut m = Motion::default();
            let mut s = Status::zeroed();
            s.tempo = 149;
            let tick = 120000 / 149;
            let mut previous = None;
            let mut moves = 0;
            for frame in 0..hz * 5 {
                let samples = (frame * 48000 / hz) / 512 * 512;
                let t = samples / tick;
                let (n, begin, speed) = match t % 12 {
                    0..=3 => (0, 0, 4),
                    4..=7 => (1, 4, 4),
                    8..=9 => (2, 8, 2),
                    _ => (3, 10, 2),
                };
                let row = t / 12 * 4 + n;
                s.order = (row / 64) as u16;
                s.row = (row % 64) as u16;
                s.speed = speed;
                s.ticks_left = speed - (t % 12 - begin) as u16;
                s.tick_phase = ((samples % tick) * 65535 / tick) as u16;
                m.advance(&s, frame as f64 / hz as f64, true);
                let pos = row * 8 + m.pixels();
                if let Some(p) = previous {
                    assert!(
                        (0..=5).contains(&(pos - p)),
                        "frame {frame} moved from {p} to {pos}"
                    );
                    if pos > p {
                        moves += 1
                    }
                }
                previous = Some(pos);
            }
            assert!(moves > hz * 4);
        }
    }
    #[test]
    fn late_snapshot_does_not_skip_a_whole_row() {
        let mut s = Status::zeroed();
        s.tempo = 149;
        s.speed = 2;
        s.row = 45;
        s.ticks_left = 1;
        let mut m = Motion::default();
        let mut last = 0;
        for frame in 0..=5 {
            if frame == 4 {
                s.row = 47;
            }
            m.advance(&s, frame as f64 / 60., frame == 0 || frame == 4);
            let position = i32::from(s.row) * 8 + m.pixels();
            if frame != 0 {
                assert!((0..=5).contains(&(position - last)));
            }
            last = position;
        }
    }

    #[test]
    fn meters_decay_with_elapsed_time_and_clear_on_stop() {
        let mut levels = vec![];
        for hz in [60, 120] {
            let mut s = Status::zeroed();
            let mut m = Motion::default();
            m.advance(&s, 0., true);
            s.channel[63].volume = 128;
            for i in 1..=hz / 10 {
                m.advance(&s, i as f64 / hz as f64, true);
            }
            assert!(m.level(63) > 125.);
            s.channel[63].volume = 0;
            for i in hz / 10 + 1..=hz / 5 {
                m.advance(&s, i as f64 / hz as f64, true);
            }
            assert!((40.0..55.0).contains(&m.level(63)));
            levels.push(m.level(63));
            assert_eq!(Motion::default().level(63), 0.);
        }
        assert!((levels[0] - levels[1]).abs() < 0.01);
    }
}
