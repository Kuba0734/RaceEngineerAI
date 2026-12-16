//! Coaching calls: lap times, sector gains/losses, race pace, overtakes, half distance, lapped
//! cars, encouragement, stint briefing and stint end, session recap, run debrief, quali release
//! and quali summary.

use super::{Ctx, Memory};
use crate::calls::engine::CallRequest;
use crate::games::provider::{RainIntensity, SessionPhase, TrackGrip};
use crate::race::state::{LapRecord, RaceEvent};
use crate::storage::settings::SessionKind;

/// Sector with the largest absolute difference `a − b` (seconds): (sector, difference).
fn biggest_sector_delta(a: &[Option<i32>; 3], b: &[Option<i32>; 3]) -> Option<(usize, f32)> {
    (0..3).filter_map(|k| Some((k, (a[k]? - b[k]?) as f32 / 1000.0))).max_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
}

/// Sector where `a` loses most against `b` (seconds, > 0 = loss).
fn worst_sector(a: &[Option<i32>; 3], b: &[Option<i32>; 3]) -> Option<(usize, f32)> {
    (0..3).filter_map(|k| Some((k, (a[k]? - b[k]?) as f32 / 1000.0))).max_by(|x, y| x.1.total_cmp(&y.1))
}

fn clean(l: &LapRecord) -> bool {
    l.valid && l.clean && !l.in_lap && !l.out_lap
}

pub fn on_event(ctx: &mut Ctx, mem: &mut Memory, ev: &RaceEvent) {
    match ev {
        RaceEvent::LapCompleted(rec) => {
            lap_time(ctx, rec);
            sector_delta(ctx, rec);
            encourage(ctx, rec);
            if ctx.kind == SessionKind::Race {
                race_pace(ctx);
                stint_end(ctx, mem);
            }
        }
        RaceEvent::PitExit { .. } => {
            mem.run_laps_start = ctx.state.laps.len();
            mem.handling_verdict = None;
            mem.push_ok_said = false;
            if ctx.kind == SessionKind::Race {
                stint_briefing(ctx);
            }
        }
        RaceEvent::PitEntry if ctx.kind != SessionKind::Race => run_debrief(ctx, mem),
        RaceEvent::Finished | RaceEvent::SessionPhaseChanged(SessionPhase::PostSession | SessionPhase::Results) if ctx.kind == SessionKind::Qualifying && !mem.quali_summary_done => {
            mem.quali_summary_done = true;
            quali_summary(ctx);
        }
        _ => {}
    }
}

pub fn tick(ctx: &mut Ctx, mem: &mut Memory) {
    recap(ctx, mem);
    release(ctx, mem);
    if ctx.state.race_running() {
        overtake(ctx, mem);
        halfway(ctx, mem);
        lapped_ahead(ctx);
    }
}

fn lap_time(ctx: &mut Ctx, rec: &LapRecord) {
    if ctx.kind != SessionKind::Practice || rec.time_ms <= 0 || rec.out_lap {
        return;
    }
    let t = ctx.fmt.laptime(rec.time_ms);
    if !rec.valid {
        ctx.push(CallRequest::new("lap.time").variant("invalid").p("laptime", t));
        return;
    }
    // A new best is the personal best call's job.
    let best_before = ctx.state.laps.iter().filter(|l| l.valid && l.lap != rec.lap).map(|l| l.time_ms).min();
    match best_before {
        Some(b) if rec.time_ms > b => ctx.push(CallRequest::new("lap.time").variant("slower").p("laptime", t).p("tenths", ctx.fmt.tenths((rec.time_ms - b) as f32 / 1000.0))),
        Some(_) => {}
        None => ctx.push(CallRequest::new("lap.time").p("laptime", t)),
    }
}

fn sector_delta(ctx: &mut Ctx, rec: &LapRecord) {
    if !clean(rec) {
        return;
    }
    let s = ctx.state;
    let Some(best) = s.laps.iter().filter(|l| l.valid && l.lap != rec.lap).min_by_key(|l| l.time_ms) else { return };
    let Some((k, d)) = biggest_sector_delta(&rec.sectors, &best.sectors) else { return };
    if d.abs() < ctx.th("lap.sector_delta", "min_s") as f32 {
        return;
    }
    let sub = if d > 0.0 { "loss" } else { "gain" };
    ctx.push(CallRequest::new("lap.sector_delta").variant(sub).p("sector_word", ctx.fmt.ordinal_sector(k)).p("tenths", ctx.fmt.tenths(d)));
}

/// A clearly better lap than the last few: a word of encouragement (cooldown in the catalog).
fn encourage(ctx: &mut Ctx, rec: &LapRecord) {
    if !clean(rec) || ctx.kind == SessionKind::Qualifying || ctx.settings.personality.praise == crate::storage::settings::Level3::Off {
        return;
    }
    let s = ctx.state;
    let before: Vec<i32> = s.laps.iter().rev().filter(|l| clean(l) && l.lap != rec.lap).take(3).map(|l| l.time_ms).collect();
    if before.len() < 3 {
        return;
    }
    // A personal best has its own call.
    if s.laps.iter().filter(|l| l.valid && l.lap != rec.lap).all(|l| rec.time_ms < l.time_ms) {
        return;
    }
    let avg = before.iter().map(|x| f64::from(*x)).sum::<f64>() / before.len() as f64;
    if (avg - f64::from(rec.time_ms)) / 1000.0 >= ctx.th("crew.encourage", "improve_s") {
        ctx.push(CallRequest::new("crew.encourage"));
    }
}

/// Own average of the last clean laps against the last laps of the cars around.
fn race_pace(ctx: &mut Ctx) {
    let s = ctx.state;
    let mine: Vec<i32> = s.laps.iter().rev().filter(|l| clean(l)).take(3).map(|l| l.time_ms).collect();
    if mine.len() < 3 {
        return;
    }
    let my_avg = mine.iter().map(|x| f64::from(*x)).sum::<f64>() / 3.0;
    let pos = s.player_position();
    let around = ctx.th("race.pace", "cars_around") as i32;
    let theirs: Vec<f64> = s
        .cars
        .iter()
        .filter(|c| s.is_rival(c) && (s.rank(c) - pos).abs() <= around && !c.location.in_pits())
        .filter_map(|c| c.last_lap_ms.filter(|t| *t > 0).map(f64::from))
        // An in-lap or a car stuck behind an accident is no pace reference.
        .filter(|t| *t < my_avg * 1.05)
        .collect();
    if theirs.is_empty() {
        return;
    }
    let their_avg = theirs.iter().sum::<f64>() / theirs.len() as f64;
    let d = ((my_avg - their_avg) / 1000.0) as f32;
    let min = ctx.th("race.pace", "min_tenths") as f32 / 10.0;
    let sub = if d <= -min {
        "faster"
    } else if d >= min {
        "slower"
    } else {
        "equal"
    };
    ctx.push(CallRequest::new("race.pace").variant(sub).p("pace", ctx.fmt.laptime(my_avg as i32)).p("tenths", ctx.fmt.tenths(d)));
}

/// "Box next lap" / "box this lap" when the fuel does not reach the flag.
fn stint_end(ctx: &mut Ctx, mem: &mut Memory) {
    let fs = ctx.state.fuel_strategy(ctx.settings);
    if fs.per_lap_l <= 0.0 || fs.enough || fs.from_clean_laps < 1 {
        return;
    }
    let sub = if fs.laps_possible < 1.0 {
        "this_lap"
    } else if fs.laps_possible < 2.0 {
        "next_lap"
    } else {
        return;
    };
    let lap = ctx.lap();
    if mem.stint_end_said == Some((lap, sub)) {
        return;
    }
    mem.stint_end_said = Some((lap, sub));
    ctx.push(CallRequest::new("stint.end").variant(sub));
}

fn stint_briefing(ctx: &mut Ctx) {
    let s = ctx.state;
    let fs = s.fuel_strategy(ctx.settings);
    if fs.per_lap_l <= 0.0 || fs.laps_possible <= 0.0 {
        return;
    }
    let tyres = ctx.frag(if s.frame.rain_tyres { "stint.tyres:wet" } else { "stint.tyres:slicks" }, &[]);
    let plan_part = if fs.enough {
        ctx.frag("stint.plan_part:finish", &[])
    } else {
        ctx.engine.crew.plan_pit_lap.filter(|l| *l > ctx.lap()).map(|l| ctx.frag("stint.plan_part:lap", &[("lap", l.to_string())])).unwrap_or_default()
    };
    ctx.push(CallRequest::new("stint.briefing").p("tyres", tyres).p("laps", ctx.fmt.laps(fs.laps_possible.floor())).p("plan_part", plan_part));
}

/// Position changes on track, held for a moment (side by side is no pass yet). Changes caused
/// by pit stops are taken over silently.
fn overtake(ctx: &mut Ctx, mem: &mut Memory) {
    let s = ctx.state;
    let pos = s.player_position();
    if pos <= 0 {
        return;
    }
    if mem.ov_pos <= 0 || s.frame.in_pit_lane || ctx.lap() < 1 {
        mem.ov_pos = pos;
        mem.ov_cand = None;
        return;
    }
    if pos == mem.ov_pos {
        mem.ov_cand = None;
        return;
    }
    let since = match mem.ov_cand {
        Some((p, t)) if p == pos => t,
        _ => {
            mem.ov_cand = Some((pos, ctx.t));
            return;
        }
    };
    if ctx.t - since < ctx.th("race.overtake", "stable_s") {
        return;
    }
    let gained = pos < mem.ov_pos;
    let one = (pos - mem.ov_pos).abs() == 1;
    mem.ov_pos = pos;
    mem.ov_cand = None;
    // The other car: behind me now when I passed it, ahead when it passed me.
    let other = s.neighbour(if gained { 1 } else { -1 });
    let by_pits = other.is_none_or(|c| c.location.in_pits() || s.rivals.get(&c.id).is_some_and(|r| r.in_pits));
    if by_pits || !one {
        return;
    }
    let r = CallRequest::new("race.overtake").variant(if gained { "gained" } else { "lost" }).p("position", pos.to_string());
    let r = match other {
        Some(c) if !gained => r.p("car", ctx.fmt.car(c)),
        _ => r,
    };
    ctx.push(r);
}

fn halfway(ctx: &mut Ctx, mem: &mut Memory) {
    if mem.halfway_said {
        return;
    }
    let s = ctx.state;
    let f = &s.frame;
    let half = match (s.session.race_laps.filter(|n| *n > 1), mem.session_duration_ms) {
        (Some(n), _) => f.completed_laps * 2 >= n,
        (None, Some(total)) if total > 0.0 && f.session_time_left_ms > 0.0 => f.session_time_left_ms <= total / 2.0,
        _ => return,
    };
    if half {
        mem.halfway_said = true;
        let pos = s.player_position();
        if pos > 0 {
            ctx.push(CallRequest::new("race.halfway").p("position", pos.to_string()));
        }
    }
}

/// A car of the own class just ahead on track that is a lap down.
fn lapped_ahead(ctx: &mut Ctx) {
    let s = ctx.state;
    let Some(me) = s.player_car() else { return };
    let Some(my_progress) = me.progress else { return };
    if s.frame.in_pit_lane {
        return;
    }
    let ahead_s = ctx.th("traffic.lapped_ahead", "ahead_s") as f32;
    for r in s.relative(3) {
        if r.is_player || r.in_pits || r.gap_s <= 0.0 || r.gap_s > ahead_s {
            continue;
        }
        let Some(c) = s.car(r.id) else { continue };
        if c.class_id != me.class_id || c.progress.is_none_or(|p| my_progress - p < 0.5) {
            continue;
        }
        let gap = ctx.fmt.num(r.gap_s, 1);
        ctx.push(CallRequest::new("traffic.lapped_ahead").p("car", ctx.fmt.car(c)).p("gap", gap).key(c.id.to_string()));
        return;
    }
}

/// Stationary in the pits.
fn standing_in_pits(ctx: &Ctx) -> bool {
    let f = &ctx.state.frame;
    (f.in_pit_box || f.in_pit_lane) && f.speed_kmh < 1.0
}

/// Once per session, before the first run: what earlier sessions here brought.
fn recap(ctx: &mut Ctx, mem: &mut Memory) {
    if mem.recap_done || !mem.radio_check_done || mem.greeting_at.is_some() {
        return;
    }
    let s = ctx.state;
    // Started driving, or the race is on: too late for a recap.
    if !s.laps.is_empty() || s.race_running() {
        mem.recap_done = true;
        return;
    }
    let Some(r) = &s.recap else { return };
    if !standing_in_pits(ctx) || mem.live_since.is_some_and(|t| ctx.t - t < 15.0) {
        return;
    }
    mem.recap_done = true;
    if r.first_time {
        ctx.push(CallRequest::new("session.recap").variant("first"));
        return;
    }
    let weekend_part = match (r.weekend_sessions, r.weekend_best_ms) {
        (n, Some(b)) if n > 0 => ctx.frag("session.recap_weekend", &[("sessions", n.to_string()), ("best", ctx.fmt.laptime(b as i32))]),
        _ => String::new(),
    };
    let last_part = match (r.last_days, r.last_best_ms) {
        (Some(d), Some(b)) => ctx.frag("session.recap_last", &[("days", d.to_string()), ("best", ctx.fmt.laptime(b as i32))]),
        _ => String::new(),
    };
    if weekend_part.is_empty() && last_part.is_empty() {
        return;
    }
    ctx.push(CallRequest::new("session.recap").p("weekend_part", weekend_part).p("last_part", last_part));
}

/// Back in the pits after a run in practice or qualifying: best lap of the run, where the time
/// is, and a setup change only when a handling problem was measured.
fn run_debrief(ctx: &mut Ctx, mem: &mut Memory) {
    let s = ctx.state;
    let start = mem.run_laps_start.min(s.laps.len());
    let run = &s.laps[start..];
    mem.run_laps_start = s.laps.len();
    if (run.len() as f64) < ctx.th("practice.run_debrief", "min_laps") {
        return;
    }
    let Some(best) = run.iter().filter(|l| l.valid && l.time_ms > 0).min_by_key(|l| l.time_ms) else { return };
    // Theoretical best of the session per sector.
    let mut ideal = [None; 3];
    for (k, slot) in ideal.iter_mut().enumerate() {
        *slot = s.laps.iter().filter(|l| l.valid).filter_map(|l| l.sectors[k]).min();
    }
    let sector_part = worst_sector(&best.sectors, &ideal)
        .filter(|(_, d)| *d >= 0.1)
        .map(|(k, d)| ctx.frag("run.sector_part", &[("sector_word", ctx.fmt.ordinal_sector(k)), ("tenths", ctx.fmt.tenths(d))]))
        .unwrap_or_default();
    let corner_part = crate::race::lapcompare::biggest_losses(&s.last_corner_deltas, 1, 0.1).first().map(|d| ctx.frag("run.corner_part", &[("corner", d.corner.to_string())])).unwrap_or_default();
    let setup_part = match mem.handling_verdict {
        Some("understeer_entry") => ctx.frag("run.setup_part:understeer", &[]),
        Some("oversteer_exit") => ctx.frag("run.setup_part:oversteer", &[]),
        _ => String::new(),
    };
    mem.handling_verdict = None;
    ctx.push(CallRequest::new("practice.run_debrief").p("best", ctx.fmt.laptime(best.time_ms)).p("sector_part", sector_part).p("corner_part", corner_part).p("setup_part", setup_part));
}

/// Waiting in the pits: rain on the way (practice and qualifying), or in qualifying the moment
/// that leaves exactly an out-lap and the set number of flying laps.
fn release(ctx: &mut Ctx, mem: &mut Memory) {
    let s = ctx.state;
    let f = &s.frame;
    if !standing_in_pits(ctx) || s.session.phase != SessionPhase::Session || f.session_time_left_ms <= 0.0 {
        return;
    }
    let w = &f.weather;
    if !mem.release_said[2] && w.rain_now == RainIntensity::None && (w.rain_10min > RainIntensity::Drizzle || w.rain_30min > RainIntensity::Drizzle) {
        mem.release_said[2] = true;
        ctx.push(CallRequest::new("quali.release").variant("rain"));
        return;
    }
    if ctx.kind != SessionKind::Qualifying {
        return;
    }
    let lap_ms = s.best_valid_lap().map(|l| l.time_ms).filter(|t| *t > 0).or_else(|| s.session.est_lap_s.map(|e| (e * 1000.0) as i32)).unwrap_or(0);
    if lap_ms <= 0 {
        return;
    }
    let lap = f64::from(lap_ms);
    let laps = ctx.th("quali.release", "laps").max(1.0);
    let margin = ctx.th("quali.release", "margin_s") * 1000.0;
    // Out-lap: slower than a flying lap, plus the way out of the pit lane.
    let needed = lap * 1.15 + lap * laps;
    let left = f.session_time_left_ms;
    if !mem.release_said[0] && left <= needed + margin && left > needed {
        mem.release_said[0] = true;
        let r = if laps > 1.0 { CallRequest::new("quali.release").variant("go_laps").p("laps", format!("{}", laps as i32)) } else { CallRequest::new("quali.release").variant("go") };
        ctx.push(r);
        return;
    }
    // The track still gaining grip (grip status, ACC): stay in while there is time.
    if !mem.release_said[1] && left > needed + margin + 120_000.0 && matches!(w.grip, TrackGrip::Green | TrackGrip::Fast) {
        mem.release_said[1] = true;
        ctx.push(CallRequest::new("quali.release").variant("hold"));
    }
}

fn quali_summary(ctx: &mut Ctx) {
    let s = ctx.state;
    let Some(mine) = s.best_valid_lap() else { return };
    let pos = s.player_position();
    if pos <= 0 {
        return;
    }
    let pole = s.cars.iter().filter(|c| !c.is_player).filter(|c| c.best_lap_ms.is_some_and(|t| t > 0)).min_by_key(|c| c.best_lap_ms.unwrap_or(i32::MAX));
    let gap_part = match pole.and_then(|c| c.best_lap_ms) {
        Some(p) if mine.time_ms > p && pos > 1 => ctx.frag("quali.gap_part", &[("gap", ctx.fmt.gap((mine.time_ms - p) as f32 / 1000.0))]),
        _ => String::new(),
    };
    let sector_part = pole
        .filter(|_| pos > 1)
        .and_then(|c| worst_sector(&mine.sectors, &c.best_splits))
        .filter(|(_, d)| *d >= 0.05)
        .map(|(k, d)| ctx.frag("quali.summary_sector", &[("sector_word", ctx.fmt.ordinal_sector(k)), ("tenths", ctx.fmt.tenths(d))]))
        .unwrap_or_default();
    ctx.push(CallRequest::new("quali.summary").p("position", pos.to_string()).p("best", ctx.fmt.laptime(mine.time_ms)).p("gap_part", gap_part).p("sector_part", sector_part));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sector_deltas() {
        let a = [Some(30_000), Some(40_500), Some(38_000)];
        let b = [Some(30_100), Some(40_100), Some(38_050)];
        assert_eq!(biggest_sector_delta(&a, &b).map(|x| x.0), Some(1));
        let a = [Some(29_500), Some(40_150), Some(38_000)];
        let (k, d) = biggest_sector_delta(&a, &b).unwrap();
        assert_eq!(k, 0);
        assert!((d + 0.6).abs() < 1e-4);
        assert_eq!(worst_sector(&a, &b).map(|x| x.0), Some(1));
    }
}
