//! The limit on all loops of an invocation together (`VICTORY_LOOP_TOTAL`,
//! `lower/total.rs`): hand-written GFX10 programs lowered with it and without,
//! validated by `dxil.dll` when present, and run on WARP. On WARP only: a loop
//! that runs away on the card would take the card from whatever else uses it.

use super::folded_tests::Code;
use super::host::{Dispatch, Host, Root, View};
use super::lower::Party;
use super::{GROUP_SYNC_FOR_TESTS, HostShader, LOOP_TOTAL_FOR_TESTS, LoopTotal, lower, validator, with_shader_opt};
use crate::fold::{Src, int, sgpr, vgpr};
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

const EXEC: u8 = 126;
/// What a compute loop of unknown count runs per entry (`Lower::loop_cap`).
const CAP: u32 = 1 << 12;

/// A wave32 compute program of 32 threads (thread index in v0) with 4 root constants in
/// s0..s3 and a raw UAV's descriptor in s[8:11], then `body`.
fn native(body: Vec<u32>) -> NativeProgram {
    let mut words = vec![
        0xBE85_0380, // s_mov_b32 s5, 0
        0x3D << 26 | 0x02 << 18 | 8 << 6 | 2,
        125 << 25, // s_load_dwordx4 s[8:11], s[4:5], 0
    ];
    words.extend(body);
    words.push(0xBF81_0000);
    NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 16,
        layout: vec![
            RootParam {
                root: RootType::Constants,
                table_offset_dwords: 0,
                sgprs: 4,
                base_register: 0,
                user_data: 0,
                slot: 0,
            },
            RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 4,
                slot: 1,
            },
        ],
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        }],
        io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [32, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

/// `native` lowered with `total`, validated; with who goes round its counted loops together.
fn lowered(native: &NativeProgram, total: LoopTotal) -> (HostShader, Vec<Party>) {
    let l = lowered_as(native, total, false);
    (l.shader, l.parties)
}

struct With {
    shader: HostShader,
    parties: Vec<Party>,
    /// Loops whose lanes stop together though each has a count of its own.
    together: usize,
    has_abort: bool,
    group_barriers: u32,
}

/// [`lowered`]; with `host_wide`, every branch that closes or leaves a loop is one the host
/// wave takes together (`VICTORY_LOOPS_WAVE`).
fn lowered_as(native: &NativeProgram, total: LoopTotal, host_wide: bool) -> With {
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let mut st = structure::structure(&p).expect("structure");
    if host_wide {
        let loops = lower::loop_branches(&p, &st);
        st = structure::structure_wide_host(&p, &Default::default(), &loops).expect("structure_wide_host");
        assert!(!st.host_wide.is_empty());
    }
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("track");
    let io = io::raise(&p, native).expect("io::raise");
    let was = LOOP_TOTAL_FOR_TESTS.replace(Some(total));
    let lowered = lower::lower(&lower::Parts {
        native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
    });
    LOOP_TOTAL_FOR_TESTS.set(was);
    let lowered = lowered.expect("lower");
    let shader = HostShader {
        ray_queries: Default::default(),
        stage: native.stage,
        dxil: lowered.dxil,
        user_data: lowered.user_data,
        samplers: lowered.samplers,
        static_samplers: Vec::new(),
        root_cbvs: lowered.root_cbvs,
        root_srvs: lowered.root_srvs,
        root_uavs: lowered.root_uavs,
        root_indexed_views: res.root_indexed_views,
    };
    match validator::Validator::load(validator::Validator::default_path().as_deref()) {
        Ok(mut v) => {
            if let Err(e) = v.validate(&mut shader.dxil.clone()) {
                panic!("DXIL validation failed: {e}\n{}", super::tests::dump_dxil(&shader.dxil).unwrap_or_default());
            }
        }
        Err(_) => eprintln!("no dxil.dll; validation skipped"),
    }
    With {
        shader,
        parties: lowered.total_loops,
        together: lowered.total_together,
        has_abort: lowered.has_abort,
        group_barriers: lowered.group_barriers,
    }
}

/// The dword each of 32 lanes wrote, on WARP.
fn run(shader: &HostShader, constants: [u32; 4]) -> Option<Vec<u32>> {
    let _one = super::valu_tests::ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(host) = Host::new(true) else {
        eprintln!("no WARP; not run");
        return None;
    };
    let (root, pso) = host.compute_pipeline(shader).expect("compute pipeline");
    let mut ud = vec![0u32; shader.user_data_dwords().max(1) as usize];
    for u in &shader.user_data {
        if u.root == RootType::Constants {
            ud[u.index as usize] = constants[u.dword as usize];
        }
    }
    let out = host
        .dispatch(
            &root,
            &pso,
            &Dispatch {
                roots: vec![(0, Root::Constants(ud))],
                views: &[View::RawUav(32)],
                samplers: &[],
                groups: [1, 1, 1],
            },
        )
        .expect("dispatch");
    Some(out[0].clone())
}

/// The inner body's runs of two nested loops that end after `outer` and `inner` runs (0:
/// never), where the loops count together up to `limit` from `count` on: the runs, the count
/// behind them, and whether the inner loop was cut short.
fn nest(outer: u32, inner: u32, limit: u32, mut count: u32) -> (u32, u32, bool) {
    let (mut runs, mut i, mut cut) = (0, 0, false);
    loop {
        i += 1;
        let mut j = 0;
        loop {
            j += 1;
            runs += 1;
            if j == inner {
                break;
            }
            if j >= CAP || count + 1 >= limit {
                cut = true;
                break;
            }
            count += 1;
        }
        if i == outer || i >= CAP || count + 1 >= limit {
            return (runs, count, cut);
        }
        count += 1;
    }
}

/// Two nested scalar loops that count v1 up: the outer ends after s1 runs, the inner after
/// s0 (0: never); `barrier`: the threads of the group meet in the inner one. From s12 on.
fn scalar_nest(c: &mut Code, names: [&'static str; 2], barrier: bool) {
    c.a.sop1("s_mov_b32", 12, int(0));
    c.label(names[0]);
    c.a.sop1("s_mov_b32", 13, int(0));
    c.label(names[1]);
    if barrier {
        c.a.sopp("s_barrier", 0);
    }
    c.vop2("v_add_nc_u32", 1, int(1), 1);
    c.a.sop2("s_add_u32", 13, sgpr(13), int(1));
    c.a.sopc("s_cmp_lg_u32", sgpr(13), sgpr(0));
    c.branch("s_cbranch_scc1", names[1]);
    c.a.sop2("s_add_u32", 12, sgpr(12), int(1));
    c.a.sopc("s_cmp_lg_u32", sgpr(12), sgpr(1));
    c.branch("s_cbranch_scc1", names[0]);
}

/// Two nested loops each lane leaves for itself, counting v1 up: the outer after v7 runs, the
/// inner after v6 (0: never). `jump`: the inner one is closed by a plain jump.
fn lane_nest(c: &mut Code, names: [&'static str; 3], jump: bool) {
    c.a.vop1("v_mov_b32", 3, int(0));
    c.a.sop1("s_mov_b32", 14, sgpr(EXEC));
    c.label(names[0]);
    c.a.vop1("v_mov_b32", 4, int(0));
    c.a.sop1("s_mov_b32", 15, sgpr(EXEC));
    c.label(names[1]);
    c.vop2("v_add_nc_u32", 1, int(1), 1);
    c.vop2("v_add_nc_u32", 4, int(1), 4);
    c.vopc("v_cmpx_ne_u32", vgpr(4), 6);
    if jump {
        c.branch("s_cbranch_execz", names[2]);
        c.branch("s_branch", names[1]);
    } else {
        c.branch("s_cbranch_execnz", names[1]);
    }
    c.label(names[2]);
    c.a.sop1("s_mov_b32", EXEC, sgpr(15));
    c.vop2("v_add_nc_u32", 3, int(1), 3);
    c.vopc("v_cmpx_ne_u32", vgpr(3), 7);
    c.branch("s_cbranch_execnz", names[0]);
    c.a.sop1("s_mov_b32", EXEC, sgpr(14));
}

/// v1 = 0, then `body`, then v1 to the lane's dword.
fn program(body: impl FnOnce(&mut Code)) -> NativeProgram {
    let mut c = Code::default();
    c.a.vop1("v_mov_b32", 1, int(0));
    body(&mut c);
    c.vop2("v_lshlrev_b32", 2, int(2), 0);
    c.store(1, 2, 0);
    native(c.words())
}

const LANE: [&str; 3] = ["lane outer", "lane inner", "lane out"];
const SCALAR: [&str; 2] = ["scalar outer", "scalar inner"];

/// v6 = v0 & s0, v7 = v0 & s1: the runs of a lane's loops.
fn lane_bounds(c: &mut Code) {
    c.vop2("v_and_b32", 6, sgpr(0), 0);
    c.vop2("v_and_b32", 7, sgpr(1), 0);
}

#[test]
fn nested_loops_that_never_end_stop_at_the_total() {
    let nest_of = program(|c| scalar_nest(c, SCALAR, false));
    for limit in [10_000, 4_096, 100] {
        let (shader, parties) = lowered(&nest_of, LoopTotal::Each(limit));
        assert_eq!(parties, [Party::Group; 2]);
        // Neither loop ends (both counts are read as 0, as from a buffer that is not there);
        // only the inner one does not; only the outer one does not.
        for (inner, outer) in [(0, 0), (0, 3), (5, 0), (0, 1)] {
            let Some(out) = run(&shader, [inner, outer, 0, 0]) else { return };
            let want = nest(outer, inner, limit, 0).0;
            assert_eq!(out, vec![want; 32], "inner {inner}, outer {outer}, limit {limit}");
        }
        assert_eq!(nest(0, 0, limit, 0), (limit, limit - 1, true));
    }
    let (shader, _) = lowered(&nest_of, LoopTotal::Stage);
    let Some(out) = run(&shader, [0; 4]) else { return };
    assert_eq!(out, vec![65_536; 32], "the limit of a compute program");
}

#[test]
fn nested_loops_under_the_total_run_as_without_it() {
    let nest_of = program(|c| scalar_nest(c, SCALAR, false));
    let (off, none) = lowered(&nest_of, LoopTotal::Off);
    let (on, parties) = lowered(&nest_of, LoopTotal::Stage);
    assert_eq!((none.len(), parties.len()), (0, 2));
    assert_ne!(off.dxil, on.dxil);
    // The last runs one back edge fewer than the limit.
    for (inner, outer) in [(1, 1), (7, 5), (64, 100), (4_096, 1), (1, 4_096), (256, 256)] {
        let (Some(a), Some(b)) = (run(&off, [inner, outer, 0, 0]), run(&on, [inner, outer, 0, 0])) else { return };
        assert_eq!(a, vec![inner * outer; 32], "{inner} x {outer} without");
        assert_eq!(a, b, "{inner} x {outer}");
    }
    let lanes = program(|c| {
        c.vop2("v_and_b32", 6, int(3), 0);
        c.vop2("v_add_nc_u32", 6, int(1), 6);
        c.vop2("v_lshrrev_b32", 7, int(2), 0);
        c.vop2("v_add_nc_u32", 7, int(1), 7);
        lane_nest(c, LANE, false);
    });
    let (off, _) = lowered(&lanes, LoopTotal::Off);
    let (on, parties) = lowered(&lanes, LoopTotal::Stage);
    assert_eq!(parties, [Party::Lane; 2]);
    let want: Vec<u32> = (0..32).map(|l| (l % 4 + 1) * (l / 4 + 1)).collect();
    for s in [&off, &on] {
        let Some(out) = run(s, [0; 4]) else { return };
        assert_eq!(out, want);
    }
}

/// Each lane to its own count: a lane that runs away stops at the total, the others finish.
/// A loop closed by a plain jump sends the lane out of the program (no store), as its cap does.
#[test]
fn a_lane_that_runs_away_stops_alone() {
    for jump in [false, true] {
        let lanes = program(|c| {
            lane_bounds(c);
            lane_nest(c, LANE, jump);
        });
        for limit in [10_000, 300] {
            let (shader, parties) = lowered(&lanes, LoopTotal::Each(limit));
            assert_eq!(parties, [Party::Lane; 2]);
            let Some(out) = run(&shader, [3, 12, 0, 0]) else { return };
            for lane in 0..32u32 {
                let (inner, outer) = (lane & 3, lane & 12);
                let (runs, _, cut) = nest(outer, inner, limit, 0);
                let want = if jump && cut { 0 } else { runs };
                assert_eq!(out[lane as usize], want, "lane {lane}, jump {jump}, limit {limit}");
            }
        }
    }
}

/// The count goes on behind a nest some lanes skip, and from one round of a loop around it
/// (a fixed one, which does not count itself) to the next.
#[test]
fn the_total_goes_on_through_joins_and_outer_loops() {
    let two = program(|c| {
        lane_bounds(c);
        // Lanes with bit 4 skip the first nest.
        c.vop2("v_and_b32", 8, int(16), 0);
        c.a.sop1("s_mov_b32", 16, sgpr(EXEC));
        c.vopc("v_cmpx_eq_u32", int(0), 8);
        c.branch("s_cbranch_execz", "skip");
        lane_nest(c, LANE, false);
        c.label("skip");
        c.a.sop1("s_mov_b32", EXEC, sgpr(16));
        lane_nest(c, ["outer 2", "inner 2", "out 2"], false);
    });
    let limit = 10_000;
    let (shader, parties) = lowered(&two, LoopTotal::Each(limit));
    assert_eq!(parties, [Party::Lane; 4]);
    let Some(out) = run(&shader, [3, 12, 0, 0]) else { return };
    for lane in 0..32u32 {
        let (inner, outer) = (lane & 3, lane & 12);
        let (first, count, _) = if lane & 16 == 0 { nest(outer, inner, limit, 0) } else { (0, 0, false) };
        let second = nest(outer, inner, limit, count).0;
        assert_eq!(out[lane as usize], first + second, "lane {lane}");
    }
    let round = program(|c| {
        c.a.sop1("s_mov_b32", 20, int(0));
        c.label("three times");
        scalar_nest(c, SCALAR, false);
        c.a.sop2("s_add_u32", 20, sgpr(20), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(20), int(3));
        c.branch("s_cbranch_scc1", "three times");
    });
    let (shader, parties) = lowered(&round, LoopTotal::Each(limit));
    assert_eq!(parties, [Party::Group; 2], "the fixed loop around does not count");
    for (inner, outer) in [(0, 0), (7, 9), (100, 40)] {
        let Some(out) = run(&shader, [inner, outer, 0, 0]) else { return };
        let (mut want, mut count) = (0, 0);
        for _ in 0..3 {
            let (runs, after, _) = nest(outer, inner, limit, count);
            (want, count) = (want + runs, after);
        }
        assert_eq!(out, vec![want; 32], "{inner} x {outer}, three times");
    }
}

/// A loop in front of a nest (s2 runs, 0: never) counts to the same total.
#[test]
fn a_loop_before_a_nest_counts_too() {
    let front = program(|c| {
        c.a.sop1("s_mov_b32", 16, int(0));
        c.label("front");
        c.vop2("v_add_nc_u32", 1, int(1), 1);
        c.a.sop2("s_add_u32", 16, sgpr(16), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(16), sgpr(2));
        c.branch("s_cbranch_scc1", "front");
        scalar_nest(c, SCALAR, false);
    });
    for limit in [10_000, 100] {
        let (shader, parties) = lowered(&front, LoopTotal::Each(limit));
        assert_eq!(parties, [Party::Group; 3]);
        for (before, inner, outer) in [(0, 0, 0), (40, 0, 0), (40, 3, 5)] {
            let Some(out) = run(&shader, [inner, outer, before, 0]) else { return };
            let first = if before == 0 { CAP.min(limit) } else { before };
            let want = first + nest(outer, inner, limit, first - 1).0;
            assert_eq!(out, vec![want; 32], "{before}, {inner} x {outer}, limit {limit}");
        }
    }
}

/// The lanes' own loops leave each lane another count. The loops they meet in (a barrier
/// inside) do not see it: cut by it, the lanes would leave at different rounds, and the rest
/// would wait at the barrier for good.
#[test]
fn loops_with_a_barrier_count_apart_and_no_lane_waits_for_good() {
    let both = program(|c| {
        c.vop2("v_and_b32", 6, int(15), 0);
        c.vop2("v_add_nc_u32", 6, int(1), 6);
        c.vop2("v_add_nc_u32", 7, int(8), 6);
        lane_nest(c, LANE, false);
        c.a.vop1("v_mov_b32", 1, int(0));
        scalar_nest(c, SCALAR, true);
    });
    let limit = 200;
    let (shader, parties) = lowered(&both, LoopTotal::Each(limit));
    assert_eq!(parties, [Party::Lane, Party::Lane, Party::Barrier, Party::Barrier]);
    for (inner, outer) in [(0, 0), (3, 4)] {
        let Some(out) = run(&shader, [inner, outer, 0, 0]) else { return };
        assert_eq!(out, vec![nest(outer, inner, limit, 0).0; 32], "{inner} x {outer}");
    }
}

/// Two nested scalar loops that one branch closes both, counting v1 up and storing it each
/// time: the inner after s0 runs (0: never), the outer one after s1 (tested in its header).
/// `swapped`: the branch is taken to the outer loop, not to the inner one; `scc0`: it is
/// taken on SCC 0. From s12 on; v2: the lane's address.
fn shared_nest(c: &mut Code, swapped: bool, scc0: bool) {
    let (test, branch) = match (swapped, scc0) {
        (false, false) => ("s_cmp_lg_u32", "s_cbranch_scc1"),
        (false, true) => ("s_cmp_eq_u32", "s_cbranch_scc0"),
        (true, false) => ("s_cmp_eq_u32", "s_cbranch_scc1"),
        (true, true) => ("s_cmp_lg_u32", "s_cbranch_scc0"),
    };
    c.vop2("v_lshlrev_b32", 2, int(2), 0);
    c.a.sop1("s_mov_b32", 12, int(0));
    c.branch("s_branch", "shared outer");
    c.label(if swapped { "shared body" } else { "shared inner" });
    c.vop2("v_add_nc_u32", 1, int(1), 1);
    c.store(1, 2, 0);
    c.a.sop2("s_add_u32", 13, sgpr(13), int(1));
    c.a.sopc(test, sgpr(13), sgpr(0));
    c.branch(branch, if swapped { "shared outer" } else { "shared inner" });
    if swapped {
        c.label("shared inner");
        c.branch("s_branch", "shared body");
    }
    c.label("shared outer");
    c.a.sopc("s_cmp_eq_u32", sgpr(12), sgpr(1));
    c.branch("s_cbranch_scc1", "shared out");
    c.a.sop2("s_add_u32", 12, sgpr(12), int(1));
    c.a.sop1("s_mov_b32", 13, int(0));
    c.branch("s_branch", "shared inner");
    c.label("shared out");
}

/// The inner body's runs of [`shared_nest`] and whether the lane was sent out of the program.
fn shared(outer: u32, inner: u32, limit: u32) -> (u32, bool) {
    let (mut runs, mut i, mut count) = (0, 0, 0);
    while i != outer {
        i += 1;
        let mut j = 0;
        loop {
            runs += 1;
            j += 1;
            if j == inner || j >= CAP || count + 1 >= limit {
                break;
            }
            count += 1;
        }
        if i >= CAP || count + 1 >= limit {
            return (runs, true);
        }
        count += 1;
    }
    (runs, false)
}

/// One branch closes the inner loop with one edge and the outer loop with the other: each edge
/// has its own test, so the outer one stops at the limit, too. (It had none, not even for its
/// cap: the inner loop, stopped, fell through to the outer one, which went on.)
#[test]
fn one_branch_that_closes_two_loops_stops_both() {
    const NEVER: u32 = u32::MAX;
    for (swapped, scc0) in [(false, false), (false, true), (true, false), (true, true)] {
        let what = format!("swapped {swapped}, scc0 {scc0}");
        let two = program(|c| shared_nest(c, swapped, scc0));
        for limit in [10_000, 1_000, 65_536] {
            let on = lowered_as(&two, LoopTotal::Each(limit), false);
            assert_eq!(on.parties, [Party::Group; 2], "{what}");
            assert!(on.has_abort, "{what}");
            // The inner loop never ends; neither does; only the outer one does not; and the
            // outer one's own cap, in a loop the limit leaves alone.
            for (inner, outer) in [(0, 200_000), (0, NEVER), (5, NEVER), (0, 2), (1, NEVER)] {
                let Some(out) = run(&on.shader, [inner, outer, 0, 0]) else { return };
                let (runs, _) = shared(outer, inner, limit);
                assert_eq!(out, vec![runs; 32], "{what}, inner {inner}, outer {outer}, limit {limit}");
            }
        }
        assert_eq!(shared(NEVER, 0, 1_000), (1_000, true));
        assert_eq!(shared(NEVER, 1, 65_536), (CAP, true), "the outer loop's cap");
        // Loops that end run as without the total.
        let on = lowered_as(&two, LoopTotal::Stage, false);
        let off = lowered_as(&two, LoopTotal::Off, false);
        assert!(off.parties.is_empty() && !off.has_abort, "{what}");
        for (inner, outer) in [(1, 1), (7, 5), (64, 100), (4_096, 1), (1, 4_095), (256, 255)] {
            let (Some(a), Some(b)) = (run(&off.shader, [inner, outer, 0, 0]), run(&on.shader, [inner, outer, 0, 0]))
            else {
                return;
            };
            assert_eq!(a, vec![inner * outer; 32], "{what}, {inner} x {outer} without");
            assert_eq!(a, b, "{what}, {inner} x {outer}");
        }
        // Every join has all its edges without the clean-up passes, too.
        with_shader_opt(0, || lowered_as(&two, LoopTotal::Stage, false));
    }
}

/// The same with a branch each lane takes for itself: a lane that runs away leaves the
/// program, the others finish; and a barrier behind the loops no longer waits for all of them
/// (`VICTORY_GROUP_SYNC=1`).
#[test]
fn a_lane_leaves_two_loops_one_branch_closes() {
    let lanes = |barrier: bool| {
        program(|c| {
            lane_bounds(c);
            c.vop2("v_lshlrev_b32", 2, int(2), 0);
            c.a.vop1("v_mov_b32", 3, int(0));
            c.a.sop1("s_mov_b32", 14, sgpr(EXEC));
            c.a.sop1("s_mov_b32", 15, sgpr(EXEC));
            c.branch("s_branch", "lanes outer");
            c.label("lanes inner");
            c.vop2("v_add_nc_u32", 1, int(1), 1);
            c.store(1, 2, 0);
            c.vop2("v_add_nc_u32", 4, int(1), 4);
            c.vopc("v_cmpx_ne_u32", vgpr(4), 6);
            c.branch("s_cbranch_execnz", "lanes inner");
            c.label("lanes outer");
            c.a.sop1("s_mov_b32", EXEC, sgpr(15));
            c.vopc("v_cmpx_ne_u32", vgpr(3), 7);
            c.a.sop1("s_mov_b32", 15, sgpr(EXEC));
            c.branch("s_cbranch_execz", "lanes out");
            c.vop2("v_add_nc_u32", 3, int(1), 3);
            c.a.vop1("v_mov_b32", 4, int(0));
            c.branch("s_branch", "lanes inner");
            c.label("lanes out");
            c.a.sop1("s_mov_b32", EXEC, sgpr(14));
            if barrier {
                c.a.sopp("s_barrier", 0);
            }
        })
    };
    let plain = lanes(false);
    for limit in [10_000, 300] {
        let on = lowered_as(&plain, LoopTotal::Each(limit), false);
        assert_eq!(on.parties, [Party::Lane; 2]);
        assert!(on.has_abort);
        let Some(out) = run(&on.shader, [3, 12, 0, 0]) else { return };
        for lane in 0..32u32 {
            let (inner, outer) = (lane & 3, lane & 12);
            assert_eq!(out[lane as usize], shared(outer, inner, limit).0, "lane {lane}, limit {limit}");
        }
    }
    let met = lanes(true);
    let was = GROUP_SYNC_FOR_TESTS.replace(Some(1));
    let (off, on) = (lowered_as(&met, LoopTotal::Off, false), lowered_as(&met, LoopTotal::Each(300), false));
    GROUP_SYNC_FOR_TESTS.set(was);
    assert_eq!((off.group_barriers, off.has_abort), (1, false));
    assert_eq!((on.group_barriers, on.has_abort), (0, true));
    // (with the fence alone nobody waits for the lanes that left)
    let Some(out) = run(&on.shader, [3, 12, 0, 0]) else { return };
    for lane in 0..32u32 {
        assert_eq!(out[lane as usize], shared(lane & 12, lane & 3, 300).0, "lane {lane}, with a barrier");
    }
}

/// Loops a host wave goes round together, in a branch some lanes take: the lanes bring a
/// count each, and stop in one round, when none of them may go on.
#[test]
fn a_wave_stops_together_in_a_branch_some_lanes_take() {
    fn two_ifs(c: &mut Code) {
        c.a.sop1("s_mov_b32", 16, sgpr(EXEC));
        // Lanes with bit 0 set run the first nest, those with bit 0 or 1 the second.
        c.vop2("v_and_b32", 8, int(1), 0);
        c.vopc("v_cmpx_ne_u32", int(0), 8);
        c.branch("s_cbranch_execz", "skip");
        lane_nest(c, LANE, false);
        c.label("skip");
        c.a.sop1("s_mov_b32", EXEC, sgpr(16));
        c.a.vop1("v_mov_b32", 9, vgpr(1));
        c.vop2("v_and_b32", 8, int(3), 0);
        c.vopc("v_cmpx_ne_u32", int(0), 8);
        c.branch("s_cbranch_execz", "skip 2");
        lane_nest(c, ["outer 2", "inner 2", "out 2"], false);
        c.label("skip 2");
        c.a.sop1("s_mov_b32", EXEC, sgpr(16));
        c.vop2("v_sub_nc_u32", 1, vgpr(1), 9);
    }
    let ifs = program(|c| {
        lane_bounds(c);
        two_ifs(c);
    });
    let limit = 300;
    let on = lowered_as(&ifs, LoopTotal::Each(limit), true);
    assert_eq!(on.parties, [Party::Lane; 4]);
    assert_eq!(on.together, 4);
    // Without that step each lane leaves for itself, and stops for itself.
    let apart = lowered_as(&ifs, LoopTotal::Each(limit), false);
    assert_eq!((apart.parties.len(), apart.together), (4, 0));
    let any_wave = |native: &NativeProgram, total, host_wide| {
        let was = lower::TEST_ANY_WAVE.replace(true);
        let l = lowered_as(native, total, host_wide);
        lower::TEST_ANY_WAVE.set(was);
        l.shader
    };
    let Some(out) = run(&any_wave(&ifs, LoopTotal::Each(limit), true), [0; 4]) else { return };
    let Some(alone) = run(&apart.shader, [0; 4]) else { return };
    // (a wave has 4 lanes or more)
    for lane in 0..4u32 {
        // What the second nest ran: the first one's lanes are at the limit already, and go
        // on with the others.
        let (first, second) = (lane & 1 != 0, lane & 3 != 0);
        let all = nest(0, 0, limit, 0).0;
        assert_eq!(out[lane as usize], if second { all } else { 0 }, "lane {lane}");
        assert_eq!(alone[lane as usize], if first { 1 } else if second { all } else { 0 }, "lane {lane} alone");
    }
    // Loops that end run as without the total.
    let end = program(|c| {
        c.vop2("v_and_b32", 6, int(3), 0);
        c.vop2("v_add_nc_u32", 6, int(1), 6);
        c.vop2("v_and_b32", 7, int(7), 0);
        c.vop2("v_add_nc_u32", 7, int(2), 7);
        two_ifs(c);
    });
    let want: Vec<u32> = (0..4).map(|l| if l & 3 != 0 { (l % 4 + 1) * (l % 8 + 2) } else { 0 }).collect();
    for total in [LoopTotal::Off, LoopTotal::Stage] {
        let Some(out) = run(&any_wave(&end, total, true), [0; 4]) else { return };
        assert_eq!(out[..4], want, "{total:?}");
    }
}

/// A barrier that is a fence only, in a loop each lane leaves for itself, is no barrier the
/// group goes round to: that loop counts lane by lane, apart from the loops around it, whose
/// barrier waits. (It shared their count, and the lanes left them in different rounds.)
#[test]
fn a_loop_with_a_fence_counts_apart_from_the_loops_that_wait() {
    let met = program(|c| {
        c.vop2("v_and_b32", 6, int(15), 0);
        c.vop2("v_add_nc_u32", 6, int(1), 6);
        c.a.sop1("s_mov_b32", 12, int(0));
        c.label("met outer");
        c.a.sop1("s_mov_b32", 13, int(0));
        c.label("met inner");
        c.a.sopp("s_barrier", 0);
        c.a.vop1("v_mov_b32", 4, int(0));
        c.a.sop1("s_mov_b32", 15, sgpr(EXEC));
        c.label("fence");
        c.a.sopp("s_barrier", 0);
        c.vop2("v_add_nc_u32", 1, int(1), 1);
        c.vop2("v_add_nc_u32", 4, int(1), 4);
        c.vopc("v_cmpx_ne_u32", vgpr(4), 6);
        c.branch("s_cbranch_execnz", "fence");
        c.a.sop1("s_mov_b32", EXEC, sgpr(15));
        c.a.sop2("s_add_u32", 13, sgpr(13), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(13), sgpr(0));
        c.branch("s_cbranch_scc1", "met inner");
        c.a.sop2("s_add_u32", 12, sgpr(12), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(12), sgpr(1));
        c.branch("s_cbranch_scc1", "met outer");
    });
    let limit = 100;
    let with = |mode: u8| {
        let was = GROUP_SYNC_FOR_TESTS.replace(Some(mode));
        let l = lowered_as(&met, LoopTotal::Each(limit), false);
        GROUP_SYNC_FOR_TESTS.set(was);
        l
    };
    let on = with(1);
    assert_eq!(on.group_barriers, 1, "the inner one is a fence");
    assert_eq!(on.parties, [Party::Barrier, Party::Barrier, Party::Lane]);
    // (where every barrier waits: lanes that come to one lane by lane are not cut out at all)
    assert_eq!(with(2).parties, [Party::Barrier; 2]);
    // (and none does: the loops around are the group's)
    assert_eq!(with(0).parties, [Party::Group, Party::Group, Party::Lane]);
    for (inner, outer) in [(0, 0), (3, 4)] {
        let Some(out) = run(&on.shader, [inner, outer, 0, 0]) else { return };
        let rounds = nest(outer, inner, limit, 0).0;
        for lane in 0..32u32 {
            let (mut runs, mut count) = (0, 0);
            for _ in 0..rounds {
                let mut j = 0;
                loop {
                    runs += 1;
                    j += 1;
                    if j == (lane & 15) + 1 || count + 1 >= limit {
                        break;
                    }
                    count += 1;
                }
            }
            assert_eq!(out[lane as usize], runs, "lane {lane}, {inner} x {outer}");
        }
    }
}

/// Programs whose loops cannot run away are the bytes they were.
#[test]
fn a_program_that_cannot_reach_the_total_is_the_same_bytes() {
    let one = program(|c| {
        c.a.sop1("s_mov_b32", 13, int(0));
        c.label("loop");
        c.vop2("v_add_nc_u32", 1, int(1), 1);
        c.a.sop2("s_add_u32", 13, sgpr(13), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(13), sgpr(0));
        c.branch("s_cbranch_scc1", "loop");
    });
    let after_another = program(|c| {
        for (l, s) in [("first", 12), ("second", 13)] {
            c.a.sop1("s_mov_b32", s, int(0));
            c.label(l);
            c.vop2("v_add_nc_u32", 1, int(1), 1);
            c.a.sop2("s_add_u32", s, sgpr(s), int(1));
            c.a.sopc("s_cmp_lg_u32", sgpr(s), sgpr(0));
            c.branch("s_cbranch_scc1", l);
        }
    });
    let fixed = program(|c| {
        c.a.sop1("s_mov_b32", 12, int(0));
        c.label("outer");
        c.a.sop1("s_mov_b32", 13, int(0));
        c.label("inner");
        c.vop2("v_add_nc_u32", 1, int(1), 1);
        c.a.sop2("s_add_u32", 13, sgpr(13), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(13), Src::Lit(200));
        c.branch("s_cbranch_scc1", "inner");
        c.a.sop2("s_add_u32", 12, sgpr(12), int(1));
        c.a.sopc("s_cmp_lg_u32", sgpr(12), Src::Lit(300));
        c.branch("s_cbranch_scc1", "outer");
    });
    for (what, native) in [("one loop", &one), ("one after another", &after_another), ("a fixed nest", &fixed)] {
        let (off, _) = lowered(native, LoopTotal::Off);
        for total in [LoopTotal::Stage, LoopTotal::Each(16)] {
            let (on, parties) = lowered(native, total);
            assert!(parties.is_empty(), "{what}");
            assert_eq!(off.dxil, on.dxil, "{what}, {total:?}");
        }
    }
    let Some(out) = run(&lowered(&fixed, LoopTotal::Stage).0, [0; 4]) else { return };
    assert_eq!(out, vec![60_000; 32]);
    // A nest whose caps multiply to fewer iterations than the limit.
    let nest_of = program(|c| scalar_nest(c, SCALAR, false));
    let (off, _) = lowered(&nest_of, LoopTotal::Off);
    let most = CAP * CAP - 1;
    assert_eq!(off.dxil, lowered(&nest_of, LoopTotal::Each(most + 1)).0.dxil);
    assert_ne!(off.dxil, lowered(&nest_of, LoopTotal::Each(most)).0.dxil);
}

/// Which programs of a local `known-shaders.bin` (`VICTORY_KNOWN_SHADERS`) the limits by stage
/// change, and whether those validate:
/// `cargo test -p victory-shader loop_total_tests -- --ignored --nocapture`.
#[test]
#[ignore = "reads a local shader cache of the title (VICTORY_KNOWN_SHADERS)"]
fn the_local_shader_cache_with_the_total() {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let Some(path) = std::env::var_os("VICTORY_KNOWN_SHADERS") else {
        eprintln!("VICTORY_KNOWN_SHADERS not set: skipped");
        return;
    };
    let bytes = std::fs::read(&path).expect("the shader cache");
    let mut all: Vec<&[u8]> = Vec::new();
    let mut pos = 0;
    while pos + 37 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[pos + 33..pos + 37].try_into().expect("4")) as usize;
        pos += 37;
        let Some(container) = bytes.get(pos..pos + len) else { break };
        pos += len;
        all.push(container);
    }
    // By stage: programs, those that do not translate, those the total changes (by the parties
    // that count, with their bytes before and after), those it makes translate otherwise, and
    // those that do not validate with it.
    #[derive(Default, Debug)]
    struct Tally {
        programs: usize,
        refused: usize,
        changed: usize,
        with: BTreeMap<String, usize>,
        before: usize,
        after: usize,
        otherwise: usize,
        invalid: usize,
    }
    let tallies: Mutex<BTreeMap<String, Tally>> = Mutex::default();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..6 {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(s, || {
                    let mut v = validator::Validator::load(validator::Validator::default_path().as_deref()).ok();
                    lower::TEST_HOST_WAVE.set(Some(32));
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(&container) = all.get(i) else { break };
                        if i.is_multiple_of(1000) {
                            eprintln!("{i} of {}", all.len());
                        }
                        LOOP_TOTAL_FOR_TESTS.set(Some(LoopTotal::Stage));
                        lower::TOTAL_LOOPS.take();
                        let on = super::translate(container);
                        let mut parties = lower::TOTAL_LOOPS.take();
                        parties.sort_unstable();
                        parties.dedup();
                        // (where no loop counted there is nothing to compare)
                        LOOP_TOTAL_FOR_TESTS.set(Some(LoopTotal::Off));
                        let off = if parties.is_empty() { None } else { Some(super::translate(container)) };
                        let parties = format!("{parties:?}");
                        let stage = match (&off, &on) {
                            (_, Ok(h)) | (Some(Ok(h)), _) => format!("{:?}", h.stage),
                            _ => "none".into(),
                        };
                        let mut line = (0, 0, 0, 0, String::new());
                        match (off, on) {
                            (Some(Ok(a)), Ok(mut b)) if a.dxil != b.dxil => {
                                let mut invalid = 0;
                                if let Some(v) = v.as_mut()
                                    && let Err(e) = v.validate(&mut b.dxil)
                                {
                                    invalid = 1;
                                    let was = v.validate(&mut a.dxil.clone()).is_ok();
                                    eprintln!("program {i} does not validate (without the total: {was}): {e}");
                                }
                                line = (1, a.dxil.len(), b.dxil.len(), invalid, parties);
                            }
                            (a, b) => {
                                let mut t = tallies.lock().unwrap();
                                let t = t.entry(stage.clone()).or_default();
                                t.refused += usize::from(b.is_err());
                                t.otherwise += usize::from(a.is_some_and(|a| a.is_ok() != b.is_ok()));
                            }
                        }
                        let mut t = tallies.lock().unwrap();
                        let t = t.entry(stage).or_default();
                        t.programs += 1;
                        t.changed += line.0;
                        t.before += line.1;
                        t.after += line.2;
                        t.invalid += line.3;
                        if line.0 == 1 {
                            *t.with.entry(line.4).or_default() += 1;
                        }
                    }
                })
                .expect("a thread");
        }
    });
    let tallies = tallies.into_inner().unwrap();
    for (stage, t) in &tallies {
        eprintln!("{stage}: {t:?}");
    }
    assert!(tallies.values().all(|t| t.invalid == 0 && t.otherwise == 0), "every changed program translates and validates");
}
