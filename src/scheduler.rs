//! Pure SM-2 scheduling. No I/O, no clock: the caller supplies `now_ms`.

/// Four review grades, mapped to SM-2 quality scores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum Grade {
    Again = 1,
    Hard = 2,
    Good = 3,
    Easy = 4,
}

impl Grade {
    pub fn from_i64(value: i64) -> Option<Self> {
        match value {
            1 => Some(Self::Again),
            2 => Some(Self::Hard),
            3 => Some(Self::Good),
            4 => Some(Self::Easy),
            _ => None,
        }
    }

    pub fn as_i64(self) -> i64 {
        self as i64
    }

    /// SM-2 quality: Again 0, Hard 3, Good 4, Easy 5.
    fn quality(self) -> f64 {
        match self {
            Self::Again => 0.0,
            Self::Hard => 3.0,
            Self::Good => 4.0,
            Self::Easy => 5.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    pub ease: f64,
    pub interval_days: i64,
    pub reps: i64,
    pub lapses: i64,
    pub due_at_ms: i64,
    pub first_reviewed_at_ms: Option<i64>,
    pub last_reviewed_at_ms: Option<i64>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            ease: 2.5,
            interval_days: 0,
            reps: 0,
            lapses: 0,
            due_at_ms: 0,
            first_reviewed_at_ms: None,
            last_reviewed_at_ms: None,
        }
    }
}

const MIN_EASE: f64 = 1.3;
const AGAIN_DELAY_MS: i64 = 10 * 60 * 1000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// Apply one review. EF is updated first, then used for the next interval.
pub fn review(mut schedule: Schedule, grade: Grade, now_ms: i64) -> Schedule {
    let q = grade.quality();
    let ease = schedule.ease + (0.1 - (5.0 - q) * (0.08 + (5.0 - q) * 0.02));
    schedule.ease = ease.max(MIN_EASE);

    if q < 3.0 {
        schedule.reps = 0;
        schedule.interval_days = 0;
        schedule.lapses += 1;
        schedule.due_at_ms = now_ms + AGAIN_DELAY_MS;
    } else {
        schedule.reps += 1;
        schedule.interval_days = match schedule.reps {
            1 => 1,
            2 => 6,
            _ => ((schedule.interval_days as f64) * schedule.ease).round() as i64,
        };
        schedule.due_at_ms = now_ms + schedule.interval_days * DAY_MS;
    }

    if schedule.first_reviewed_at_ms.is_none() {
        schedule.first_reviewed_at_ms = Some(now_ms);
    }
    schedule.last_reviewed_at_ms = Some(now_ms);
    schedule
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn good_progresses_one_six_fifteen_days() {
        let mut schedule = Schedule::default();
        schedule = review(schedule, Grade::Good, NOW);
        assert_eq!(schedule.interval_days, 1);
        assert_eq!(schedule.due_at_ms, NOW + DAY_MS);

        schedule = review(schedule, Grade::Good, NOW + DAY_MS);
        assert_eq!(schedule.interval_days, 6);
        assert_eq!(schedule.reps, 2);

        schedule = review(schedule, Grade::Good, NOW + 7 * DAY_MS);
        assert_eq!(schedule.interval_days, 15);
        assert_eq!(schedule.reps, 3);
    }

    #[test]
    fn again_resets_reps_and_due() {
        let mut schedule = Schedule::default();
        for day in 0..3 {
            schedule = review(schedule, Grade::Good, NOW + day * DAY_MS);
        }
        assert_eq!(schedule.reps, 3);

        let next = review(schedule, Grade::Again, NOW + 10 * DAY_MS);
        assert_eq!(next.reps, 0);
        assert_eq!(next.interval_days, 0);
        assert_eq!(next.lapses, 1);
        assert_eq!(next.due_at_ms, NOW + 10 * DAY_MS + AGAIN_DELAY_MS);
    }

    #[test]
    fn ease_never_drops_below_the_floor() {
        let mut schedule = Schedule::default();
        for _ in 0..10 {
            schedule = review(schedule, Grade::Again, NOW);
        }
        assert_eq!(schedule.ease, MIN_EASE);
    }

    #[test]
    fn easy_raises_ease() {
        let schedule = review(Schedule::default(), Grade::Easy, NOW);
        assert!((schedule.ease - 2.6).abs() < 1e-9, "{}", schedule.ease);
    }

    #[test]
    fn first_review_is_only_set_once() {
        let first = review(Schedule::default(), Grade::Good, NOW);
        assert_eq!(first.first_reviewed_at_ms, Some(NOW));
        let second = review(first, Grade::Good, NOW + DAY_MS);
        assert_eq!(second.first_reviewed_at_ms, Some(NOW));
        assert_eq!(second.last_reviewed_at_ms, Some(NOW + DAY_MS));
    }

    #[test]
    fn from_i64_rejects_out_of_range() {
        assert_eq!(Grade::from_i64(0), None);
        assert_eq!(Grade::from_i64(5), None);
        assert_eq!(Grade::from_i64(3), Some(Grade::Good));
    }
}
