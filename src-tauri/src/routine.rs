//! 定时任务（B5）：存在本地 config 里；后台每 30 秒看一次有没有到点的。
//! 到点时只发一个事件给小球窗口，由界面像普通提问一样在后台跑（审批卡、预算、历史都复用）。
//! 错过的（关机、睡眠）开机后补跑一次，只补最近一个周期内的；更早的不补。

use crate::agent::guard;
use chrono::{
    DateTime, Datelike, Duration, Local, Months, NaiveDate, NaiveTime, TimeZone, Timelike, Weekday,
};
use std::path::{Path, PathBuf};

pub use crate::config::routines::{Routine, Run, MAX_ROUTINES};

/// 发起一轮定时任务；仅定时派发携带到点时间，手动测试不消耗定时次数。
#[cfg_attr(feature = "gen-ipc", derive(specta::Type))]
#[derive(serde::Deserialize)]
pub struct RoutineStart {
    pub id: String,
    pub approval: String,
    pub due: i64,
}

impl Routine {
    fn approval_snapshot(&self) -> String {
        serde_json::json!([
            1,
            self.id,
            self.name,
            self.prompt,
            self.every,
            self.weekday,
            self.monthday,
            self.date,
            self.time,
            self.scope,
            self.allow
        ])
        .to_string()
    }

    pub fn is_approved(&self) -> bool {
        !self.prompt.is_empty()
            && self
                .approval
                .split_once('\n')
                .is_some_and(|(id, saved)| !id.is_empty() && saved == self.approval_snapshot())
    }

    pub(crate) fn approve(&mut self, expected: &Self, protected: &[PathBuf]) -> Result<(), String> {
        if self.approval_snapshot() != expected.approval_snapshot() {
            return Err("定时任务已修改，请重新查看后批准".into());
        }
        if self.prompt.is_empty() {
            return Err("要写上每次让它做什么".into());
        }
        if self.has_file_permissions() && self.approved_folder(protected).is_none() {
            return Err(
                "请填写实际存在的绝对文件夹路径，不能用根目录、主文件夹、敏感位置或链接".into(),
            );
        }
        if !self.is_approved() {
            self.approval = format!("{}\n{}", uuid::Uuid::new_v4(), self.approval_snapshot());
        }
        Ok(())
    }

    fn has_file_permissions(&self) -> bool {
        self.allow
            .iter()
            .any(|k| matches!(k.as_str(), "读文件" | "写入" | "删除"))
    }

    pub(crate) fn approved_folder(&self, protected: &[PathBuf]) -> Option<PathBuf> {
        if !self.has_file_permissions() {
            return None;
        }
        let path = Path::new(&self.scope);
        if !path.is_absolute() {
            return None;
        }
        let real = guard::canon(path).ok()?;
        (path == real.as_path()
            && real.is_dir()
            && !guard::too_wide(&real)
            && guard::sensitive(&real, protected).is_none())
        .then_some(real)
    }

    /// 保存不能接受前端声称的批准；配置任一批准字段改变就撤销旧批准。
    pub(crate) fn keep_approval(&mut self, old: &Self) {
        self.approval = old.approval.clone();
        if !self.is_approved() {
            self.approval.clear();
        }
    }

    pub(crate) fn verify_start<Tz: TimeZone>(
        &self,
        start: &RoutineStart,
        now: &DateTime<Tz>,
    ) -> Result<(), String> {
        if self.id != start.id || !self.is_approved() || self.approval != start.approval {
            return Err("请先批准当前定时任务及其权限范围".into());
        }
        if start.due != 0 && due(self, now) != Some(start.due) {
            return Err("这次定时任务已派发、暂停或过期".into());
        }
        Ok(())
    }
}

fn hm(t: &str) -> NaiveTime {
    NaiveTime::parse_from_str(t.trim(), "%H:%M")
        .unwrap_or(NaiveTime::from_hms_opt(9, 0, 0).unwrap())
}

fn at<Tz: TimeZone>(tz: &Tz, d: chrono::NaiveDate, t: NaiveTime) -> Option<DateTime<Tz>> {
    // 夏令时跳过的那个钟点取它之后最早的时间；重复的取第一个
    tz.from_local_datetime(&d.and_time(t))
        .earliest()
        .or_else(|| {
            tz.from_local_datetime(&(d.and_time(t) + Duration::hours(1)))
                .earliest()
        })
}

pub fn once_at<Tz: TimeZone>(r: &Routine, tz: &Tz) -> Option<DateTime<Tz>> {
    let date = NaiveDate::parse_from_str(&r.date, "%Y-%m-%d").ok()?;
    at(tz, date, hm(&r.time))
}

fn month_at<Tz: TimeZone>(r: &Routine, tz: &Tz, first: NaiveDate) -> Option<DateTime<Tz>> {
    let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
    let day = u32::from(r.monthday.clamp(1, 31)).min(last.day());
    at(tz, first.with_day(day)?, hm(&r.time))
}

fn is_workday(d: NaiveDate) -> bool {
    d.weekday().number_from_monday() <= 5
}

/// 最近一次「应该运行」的时间（≤ now）
pub fn prev_due<Tz: TimeZone>(r: &Routine, now: &DateTime<Tz>) -> Option<DateTime<Tz>> {
    let tz = now.timezone();
    let t = hm(&r.time);
    match r.every.as_str() {
        "workday" => (0..=3)
            .filter_map(|k| now.date_naive().checked_sub_signed(Duration::days(k)))
            .filter(|d| is_workday(*d))
            .filter_map(|d| at(&tz, d, t))
            .find(|c| c <= now),
        "month" => {
            let first = now.date_naive().with_day(1)?;
            [Some(first), first.checked_sub_months(Months::new(1))]
                .into_iter()
                .flatten()
                .filter_map(|d| month_at(r, &tz, d))
                .find(|c| c <= now)
        }
        "once" => once_at(r, &tz).filter(|c| c <= now),
        "hour" => {
            let base = now.date_naive().and_hms_opt(now.hour(), t.minute(), 0)?;
            let c = tz.from_local_datetime(&base).earliest()?;
            Some(if c <= *now { c } else { c - Duration::hours(1) })
        }
        "week" => {
            let want = Weekday::try_from(((r.weekday % 7) + 6) % 7).ok()?; // 0=周日 → chrono 的 Sun
            (0..8)
                .map(|k| now.date_naive() - Duration::days(k))
                .filter(|d| d.weekday() == want)
                .filter_map(|d| at(&tz, d, t))
                .find(|c| c <= now)
        }
        _ => (0..2)
            .map(|k| now.date_naive() - Duration::days(k))
            .filter_map(|d| at(&tz, d, t))
            .find(|c| c <= now),
    }
}

/// 下一次运行的时间（> now）
pub fn next_due<Tz: TimeZone>(r: &Routine, now: &DateTime<Tz>) -> Option<DateTime<Tz>> {
    let tz = now.timezone();
    match r.every.as_str() {
        "workday" => {
            return (0..=3)
                .filter_map(|k| now.date_naive().checked_add_signed(Duration::days(k)))
                .filter(|d| is_workday(*d))
                .filter_map(|d| at(&tz, d, hm(&r.time)))
                .find(|c| c > now)
        }
        "month" => {
            let first = now.date_naive().with_day(1)?;
            return [Some(first), first.checked_add_months(Months::new(1))]
                .into_iter()
                .flatten()
                .filter_map(|d| month_at(r, &tz, d))
                .find(|c| c > now);
        }
        "once" => return once_at(r, &tz).filter(|c| c > now && c.timestamp() > r.last),
        "day" | "week" => {
            // 按本地日期找下一个钟点，和 prev_due 共用 at；跨夏令时的一天不一定是 24 小时。
            let time = hm(&r.time);
            let weekly = r.every == "week";
            let weekday = u32::from(r.weekday % 7);
            return (0..=7)
                .filter_map(|k| now.date_naive().checked_add_signed(Duration::days(k)))
                .filter(|d| !weekly || d.weekday().num_days_from_sunday() == weekday)
                .filter_map(|d| at(&tz, d, time))
                .find(|c| c > now);
        }
        _ => {}
    }
    let period = period(r);
    // 每小时计划仍从「最近一次」往后加一个周期。
    let p = prev_due(r, now)?;
    let mut n = p + period;
    if n <= *now {
        n += period;
    }
    prev_due(r, &n).filter(|x| x > now).or(Some(n))
}

fn period(r: &Routine) -> Duration {
    match r.every.as_str() {
        "hour" => Duration::hours(1),
        "week" => Duration::weeks(1),
        "month" => Duration::days(31),
        _ => Duration::days(1),
    }
}

/// 现在要不要跑：最近一次该跑的时间在上次之后，并且没有过一个周期那么久（太久以前错过的不补）
pub fn due<Tz: TimeZone>(r: &Routine, now: &DateTime<Tz>) -> Option<i64> {
    if !r.on {
        return None;
    }
    let p = prev_due(r, now)?;
    let ts = p.timestamp();
    (ts > r.last && now.timestamp() - ts < period(r).num_seconds()).then_some(ts)
}

/// 到点先记账，避免重启或下次轮询时重复派发。
pub fn mark_due<Tz: TimeZone>(r: &mut Routine, now: &DateTime<Tz>) -> bool {
    let Some(ts) = due(r, now) else { return false };
    r.last = ts;
    if r.every == "once" {
        r.on = false;
    }
    true
}

/// 给 Config 用的整理：名字、时间格式、个数
pub fn clean(mut r: Routine) -> Routine {
    r.name = r.name.trim().chars().take(24).collect();
    r.prompt = r.prompt.trim().to_string();
    if r.name.is_empty() {
        r.name = r.prompt.chars().take(12).collect();
    }
    if !matches!(
        r.every.as_str(),
        "day" | "week" | "hour" | "workday" | "month" | "once"
    ) {
        r.every = "day".into();
    }
    r.weekday %= 7;
    r.monthday = r.monthday.clamp(1, 31);
    r.date = r.date.trim().to_string();
    r.scope = r.scope.trim().to_string();
    r.allow = ["读文件", "写入", "删除"]
        .into_iter()
        .filter(|kind| r.allow.iter().any(|value| value.as_str() == *kind))
        .map(str::to_string)
        .collect();
    r.time = hm(&r.time).format("%H:%M").to_string();
    r.runs.truncate(5);
    r
}

/// 以本地时区算（界面显示用）
pub fn next_local(r: &Routine) -> Option<i64> {
    next_due(r, &Local::now()).map(|d| d.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    fn tz() -> FixedOffset {
        FixedOffset::east_opt(8 * 3600).unwrap()
    }
    fn t(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<FixedOffset> {
        tz().with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }
    fn day(time: &str) -> Routine {
        Routine {
            every: "day".into(),
            time: time.into(),
            ..Routine::default()
        }
    }

    mod calendar {
        use super::*;
        use chrono::{LocalResult, NaiveDateTime};

        // 合成时区：2026 年两个周日，3 月 8 日 02:00 跳到 03:00，11 月 1 日 02:00 回到 01:00。
        #[derive(Clone, Copy, Debug)]
        struct Dst;

        fn wall(month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
            NaiveDate::from_ymd_opt(2026, month, day)
                .unwrap()
                .and_hms_opt(hour, minute, 0)
                .unwrap()
        }

        fn local(month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Dst> {
            Dst.from_local_datetime(&wall(month, day, hour, minute))
                .unwrap()
        }

        impl TimeZone for Dst {
            type Offset = FixedOffset;

            fn from_offset(_: &FixedOffset) -> Self {
                Self
            }

            fn offset_from_local_date(&self, date: &NaiveDate) -> LocalResult<FixedOffset> {
                self.offset_from_local_datetime(&date.and_time(NaiveTime::MIN))
            }

            fn offset_from_utc_date(&self, date: &NaiveDate) -> FixedOffset {
                self.offset_from_utc_datetime(&date.and_time(NaiveTime::MIN))
            }

            fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
                let summer = (wall(3, 8, 2, 0)..wall(11, 1, 1, 0)).contains(utc);
                FixedOffset::east_opt(if summer { 3600 } else { 0 }).unwrap()
            }

            fn offset_from_local_datetime(&self, dt: &NaiveDateTime) -> LocalResult<FixedOffset> {
                let winter = FixedOffset::east_opt(0).unwrap();
                let summer = FixedOffset::east_opt(3600).unwrap();
                if (wall(3, 8, 2, 0)..wall(3, 8, 3, 0)).contains(dt) {
                    LocalResult::None
                } else if (wall(11, 1, 1, 0)..wall(11, 1, 2, 0)).contains(dt) {
                    LocalResult::Ambiguous(summer, winter)
                } else if (wall(3, 8, 3, 0)..wall(11, 1, 1, 0)).contains(dt) {
                    LocalResult::Single(summer)
                } else {
                    LocalResult::Single(winter)
                }
            }
        }

        fn daily_and_sunday(time: &str) -> [Routine; 2] {
            [
                day(time),
                Routine {
                    every: "week".into(),
                    weekday: 0,
                    ..day(time)
                },
            ]
        }

        #[test]
        fn fall_back_keeps_nine_and_does_not_extend_catch_up() {
            let at_nine = local(11, 1, 9, 0);
            for r in daily_and_sunday("09:00") {
                let before = local(11, 1, 7, 30);
                assert_eq!(next_due(&r, &before), Some(at_nine));
                assert!(due(&r, &before).is_some());
                // 上一次已满 24 或 168 小时，不再补跑；今天仍要等到 09:00。
                assert_eq!(due(&r, &local(11, 1, 8, 0)), None);
                assert_eq!(due(&r, &at_nine), Some(at_nine.timestamp()));
                let next_day = if r.every == "week" { 8 } else { 2 };
                assert_eq!(next_due(&r, &at_nine), Some(local(11, next_day, 9, 0)));
            }
        }

        #[test]
        fn spring_gap_uses_the_same_shift_as_due() {
            let shifted = local(3, 8, 3, 30);
            for r in daily_and_sunday("02:30") {
                assert_eq!(next_due(&r, &local(3, 8, 3, 0)), Some(shifted));
                assert_eq!(due(&r, &shifted), Some(shifted.timestamp()));
                let next_day = if r.every == "week" { 15 } else { 9 };
                assert_eq!(next_due(&r, &shifted), Some(local(3, next_day, 2, 30)));
            }
        }

        #[test]
        fn repeated_time_only_counts_the_first_occurrence() {
            let repeated = Dst.from_local_datetime(&wall(11, 1, 1, 30));
            let first = repeated.earliest().unwrap();
            let second = repeated.latest().unwrap();
            assert!(first < second);
            for mut r in daily_and_sunday("01:30") {
                assert_eq!(next_due(&r, &local(11, 1, 0, 30)), Some(first));
                assert!(mark_due(&mut r, &first));
                assert_eq!(due(&r, &second), None);
                let next_day = if r.every == "week" { 8 } else { 2 };
                assert_eq!(next_due(&r, &first), Some(local(11, next_day, 1, 30)));
            }
        }
    }

    #[test]
    fn daily_runs_once_after_the_time() {
        let mut r = day("09:00");
        // 2026-11-20 是周五
        assert!(
            due(&r, &t(2026, 11, 20, 8, 59)).is_some(),
            "前一天 09:00 还在一个周期内，没跑过就补"
        );
        r.last = t(2026, 11, 19, 9, 0).timestamp();
        assert_eq!(due(&r, &t(2026, 11, 20, 8, 59)), None, "还没到今天的点");
        assert_eq!(
            due(&r, &t(2026, 11, 20, 9, 0)),
            Some(t(2026, 11, 20, 9, 0).timestamp())
        );
        r.last = t(2026, 11, 20, 9, 0).timestamp();
        assert_eq!(due(&r, &t(2026, 11, 20, 9, 30)), None, "跑过了不重复");
    }

    #[test]
    fn missed_runs_only_catch_up_within_one_period() {
        let mut r = day("09:00");
        r.last = t(2026, 11, 17, 9, 0).timestamp();
        // 关机三天，20 日 10:00 开机：只补 20 日 09:00 那一次
        assert_eq!(
            due(&r, &t(2026, 11, 20, 10, 0)),
            Some(t(2026, 11, 20, 9, 0).timestamp())
        );
        // 20 日 08:00 开机：19 日 09:00 那次在 23 小时前，还在一个周期内，补一次
        assert_eq!(
            due(&r, &t(2026, 11, 20, 8, 0)),
            Some(t(2026, 11, 19, 9, 0).timestamp())
        );
        r.on = false;
        assert_eq!(due(&r, &t(2026, 11, 20, 10, 0)), None, "关掉的不跑");
    }

    #[test]
    fn weekly_and_hourly() {
        // 每周五 17:00；2026-11-20 是周五
        let mut r = Routine {
            every: "week".into(),
            weekday: 5,
            time: "17:00".into(),
            ..Routine::default()
        };
        r.last = t(2026, 11, 13, 17, 0).timestamp();
        assert_eq!(due(&r, &t(2026, 11, 20, 16, 0)), None);
        assert_eq!(
            due(&r, &t(2026, 11, 20, 17, 1)),
            Some(t(2026, 11, 20, 17, 0).timestamp())
        );
        assert_eq!(
            next_due(&r, &t(2026, 11, 20, 17, 1)).unwrap(),
            t(2026, 11, 27, 17, 0)
        );
        // 周日 = 0
        let sun = Routine {
            every: "week".into(),
            weekday: 0,
            time: "20:00".into(),
            ..Routine::default()
        };
        assert_eq!(
            next_due(&sun, &t(2026, 11, 20, 12, 0)).unwrap(),
            t(2026, 11, 22, 20, 0)
        );
        // 每小时 :15
        let mut h = Routine {
            every: "hour".into(),
            time: "00:15".into(),
            ..Routine::default()
        };
        h.last = t(2026, 11, 20, 9, 15).timestamp();
        assert_eq!(due(&h, &t(2026, 11, 20, 10, 10)), None);
        assert_eq!(
            due(&h, &t(2026, 11, 20, 10, 16)),
            Some(t(2026, 11, 20, 10, 15).timestamp())
        );
        assert_eq!(
            next_due(&h, &t(2026, 11, 20, 10, 16)).unwrap(),
            t(2026, 11, 20, 11, 15)
        );
    }

    #[test]
    fn workday_crosses_weekend_without_catching_up_on_monday() {
        let r = Routine {
            every: "workday".into(),
            ..Routine::default()
        };
        assert_eq!(
            next_due(&r, &t(2026, 11, 20, 12, 0)),
            Some(t(2026, 11, 23, 9, 0))
        );
        assert_eq!(
            prev_due(&r, &t(2026, 11, 23, 8, 0)),
            Some(t(2026, 11, 20, 9, 0))
        );
        assert_eq!(due(&r, &t(2026, 11, 23, 8, 0)), None);
    }

    #[test]
    fn monthly_clamps_to_end_of_each_month() {
        let r = Routine {
            every: "month".into(),
            monthday: 31,
            ..Routine::default()
        };
        assert_eq!(
            next_due(&r, &t(2026, 1, 31, 9, 0)),
            Some(t(2026, 2, 28, 9, 0))
        );
        assert_eq!(
            next_due(&r, &t(2026, 2, 28, 9, 0)),
            Some(t(2026, 3, 31, 9, 0))
        );
        assert_eq!(
            prev_due(&r, &t(2028, 3, 1, 9, 0)),
            Some(t(2028, 2, 29, 9, 0))
        );
    }

    #[test]
    fn once_runs_and_turns_off_or_expires() {
        let mut r = Routine {
            every: "once".into(),
            date: "2026-11-30".into(),
            ..Routine::default()
        };
        let due_at = t(2026, 11, 30, 9, 0);
        assert_eq!(next_due(&r, &t(2026, 11, 29, 9, 0)), Some(due_at));
        assert!(!mark_due(&mut r, &t(2026, 11, 30, 8, 59)));
        assert!(!mark_due(&mut r.clone(), &t(2026, 12, 1, 9, 0)));
        assert!(mark_due(&mut r, &t(2026, 11, 30, 12, 0)));
        assert!(!r.on);
        assert_eq!(r.last, due_at.timestamp());
        assert!(!mark_due(&mut r, &t(2026, 11, 30, 12, 1)));
    }

    #[test]
    fn old_config_loads_without_new_schedule_or_permission_fields() {
        let cfg: crate::config::Config = serde_json::from_str(r#"{"routines":[{"id":"rt1","name":"周报","prompt":"写周报","every":"week","weekday":5,"time":"17:00","on":true,"last":42,"runs":[]}]}"#).unwrap();
        let r = &cfg.routines[0];
        assert_eq!(
            (r.every.as_str(), r.weekday, r.last, r.monthday),
            ("week", 5, 42, 1)
        );
        assert!(r.date.is_empty() && r.allow.is_empty());
    }

    #[test]
    fn routine_approval_is_required_before_claim_and_survives_restart() {
        let mut r = Routine {
            id: "rt1".into(),
            prompt: "写周报".into(),
            every: "once".into(),
            date: "2026-11-30".into(),
            ..Routine::default()
        };
        let now = t(2026, 11, 30, 9, 5);
        let mut start = RoutineStart {
            id: r.id.clone(),
            approval: "界面不能自行批准".into(),
            due: t(2026, 11, 30, 9, 0).timestamp(),
        };
        assert!(r.verify_start(&start, &now).is_err());
        assert_eq!(due(&r, &now), Some(start.due));
        assert!(r.on);

        let old = r.clone();
        r.approve(&old, &[]).unwrap();
        assert!(r.verify_start(&start, &now).is_err());
        start.approval = r.approval.clone();
        let json = serde_json::to_vec(&r).unwrap();
        let mut reloaded: Routine = serde_json::from_slice(&json).unwrap();
        assert!(reloaded.verify_start(&start, &now).is_ok());
        assert!(mark_due(&mut reloaded, &now));
        assert!(!reloaded.on);
        assert!(reloaded.verify_start(&start, &now).is_err());

        for mut changed in [
            Routine {
                prompt: "新指令".into(),
                ..r.clone()
            },
            Routine {
                scope: "新目录".into(),
                ..r.clone()
            },
            Routine {
                allow: vec!["写入".into()],
                ..r.clone()
            },
            Routine {
                time: "10:00".into(),
                ..r.clone()
            },
        ] {
            assert!(!changed.is_approved());
            changed.keep_approval(&r);
            assert!(changed.approval.is_empty());
            assert!(changed.approve(&old, &[]).is_err());
            assert!(changed.verify_start(&start, &now).is_err());
        }
    }

    #[test]
    fn legacy_routine_categories_do_not_approve_or_authorize_files() {
        let mut old: Routine =
            serde_json::from_str(r#"{"id":"rt1","prompt":"写周报","allow":["打开","发送"]}"#)
                .unwrap();
        assert!(!old.is_approved());
        old.approve(&old.clone(), &[]).unwrap();
        assert!(old.is_approved());
        assert!(old.approved_folder(&[]).is_none());

        let mut old: Routine =
            serde_json::from_str(r#"{"id":"rt1","prompt":"写周报","allow":["写入"]}"#).unwrap();
        assert!(old.approve(&old.clone(), &[]).is_err());
        assert!(!old.is_approved());
    }

    #[test]
    fn clean_fixes_bad_input() {
        let r = clean(Routine {
            name: "  ".into(),
            prompt: " 汇总未读邮件并分组 ".into(),
            every: "invalid".into(),
            weekday: 9,
            time: "25:99".into(),
            runs: vec![Run::default(); 9],
            ..Routine::default()
        });
        assert_eq!(
            (
                r.name.as_str(),
                r.every.as_str(),
                r.weekday,
                r.time.as_str(),
                r.runs.len()
            ),
            ("汇总未读邮件并分组", "day", 2, "09:00", 5)
        );
    }
}
