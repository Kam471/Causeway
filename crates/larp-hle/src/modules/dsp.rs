//! The console's audio DSP (`chad.dll`): streams that convolve blocks of
//! float samples with an impulse response (reverb), or run other block
//! transforms, on a coprocessor.
//!
//! A title connects once with a memory block for the DSP, activates
//! streams, and submits one command per block (gains, an input and an
//! output buffer). Activation hands back a status block whose second word is
//! the ticket of the last completed command and whose fourth is its result;
//! the title checks it one block later and treats a late command as an
//! overrun. Commands complete when submitted here.
//!
//! Mono convolutions of 1024-frame blocks are computed on the CPU ([`conv`]):
//! the only streams the title activates (one wet-only convolution on each
//! channel of its two reverb submixes; four 256-frame mixer blocks make one
//! command, gains 1 and 1, input and output apart). The impulse response is
//! the title's wave asset as stored, in the coprocessor's own layout:
//! 2048-float partitions of interleaved complex bins (a last partition
//! starting with the word 0xFFFFACE1 is a marker, not response), convolved
//! with a ring of the input blocks' spectra. The title's code computes no
//! transform, so the layout is read off the assets, not off the code.
// shortcut: stereo and 512-frame convolutions, and the other block
// transforms, are not computed (the title activates none); their outputs
// are zeros. A command is computed where it is submitted, on the title's
// mixer thread.
#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::Mutex;

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

const CONVOLUTION: u32 = 1;
/// Option bits that need a stereo stream, and one convolution refuses.
const STEREO_OPTIONS: u32 = 2 | 8;
const NOT_FOR_CONVOLUTION: u32 = 4;

pub struct Dsp {
    max_streams: u32,
    active: Mutex<u32>,
}

/// What activation describes.
#[repr(C, packed)]
pub struct StreamDesc {
    kind: u32,
    options: u32,
    frames: u32,
    channels: u32,
    ir_floats: u32,
    ir: *const f32,
}

/// The status block a stream's owner polls.
#[repr(C)]
pub struct Status {
    submitted: u32,
    completed: u32,
    reserved: u32,
    result: HRESULT,
}

pub struct Stream {
    dsp: *mut Dsp,
    frames: u32,
    channels: u32,
    status: Box<Status>,
    /// A mono convolution of 1024-frame blocks, computed here ([`conv`]);
    /// `None` for every other stream, whose output is silence.
    conv: Option<conv::Convolver>,
}

/// CPU convolution of mono 1024-frame blocks with a partitioned
/// frequency-domain impulse response.
pub mod conv {
    use std::sync::OnceLock;

    /// Frames in one block.
    pub const BLOCK: usize = 1024;
    /// The transform's size, and the floats in one impulse response
    /// partition (bins 0..1024, interleaved re/im).
    const N: usize = 2 * BLOCK;
    /// The first word of a trailing partition that is not response.
    const MARKER: u32 = 0xFFFF_ACE1;

    type C = (f32, f32);

    struct Fft {
        /// `(cos, sin)` of 2πk/N for k in 0..N/2.
        twiddles: Vec<C>,
        reversed: Vec<u32>,
    }

    fn fft() -> &'static Fft {
        static FFT: OnceLock<Fft> = OnceLock::new();
        FFT.get_or_init(|| {
            let bits = N.trailing_zeros();
            Fft {
                twiddles: (0..N / 2)
                    .map(|k| {
                        let a = 2.0 * std::f64::consts::PI * k as f64 / N as f64;
                        (a.cos() as f32, a.sin() as f32)
                    })
                    .collect(),
                reversed: (0..N as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect(),
            }
        })
    }

    impl Fft {
        /// In place, unnormalized: forward with e^(-2πi kn/N), inverse
        /// with e^(+2πi kn/N).
        fn run(&self, buf: &mut [C], inverse: bool) {
            for i in 0..N {
                let j = self.reversed[i] as usize;
                if i < j {
                    buf.swap(i, j);
                }
            }
            let mut len = 2;
            while len <= N {
                let half = len / 2;
                let step = N / len;
                for start in (0..N).step_by(len) {
                    for j in 0..half {
                        let (c, s) = self.twiddles[j * step];
                        let (wr, wi) = if inverse { (c, s) } else { (c, -s) };
                        let (br, bi) = buf[start + j + half];
                        let t = (br * wr - bi * wi, br * wi + bi * wr);
                        let a = buf[start + j];
                        buf[start + j] = (a.0 + t.0, a.1 + t.1);
                        buf[start + j + half] = (a.0 - t.0, a.1 - t.1);
                    }
                }
                len *= 2;
            }
        }
    }

    /// Eight complex frequency bins packed into one 64-byte cache line
    /// (32-byte aligned real lane followed by 32-byte aligned imaginary
    /// lane). From VODKA pull request 2866.
    #[repr(C, align(64))]
    #[derive(Clone, Copy)]
    struct SimdBlock {
        re: [f32; 8],
        im: [f32; 8],
    }

    impl SimdBlock {
        const ZERO: Self = Self {
            re: [0.0; 8],
            im: [0.0; 8],
        };
    }

    /// Number of 8-bin SIMD blocks per 1024-bin partition.
    const CHUNKS: usize = BLOCK / 8;
    /// Odd-stride partition spacing (129 * 64 = 8256 bytes, coprime with
    /// 64 L1d sets on 32 KiB 8-way L1d caches) so multi-partition unrolling
    /// avoids 4 KiB set-aliasing conflict misses.
    const PART_STRIDE: usize = CHUNKS + 1;

    /// Whether this CPU has AVX2 and FMA (cached). Runtime-detected even
    /// when the build targets them, so an older CPU keeps the scalar shape.
    fn has_avx2_fma() -> bool {
        #[cfg(target_arch = "x86_64")]
        {
            static HAS: OnceLock<bool> = OnceLock::new();
            *HAS.get_or_init(|| {
                std::arch::is_x86_feature_detected!("avx2")
                    && std::arch::is_x86_feature_detected!("fma")
            })
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            false
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn fft_butterfly_block_avx2(
        are: &mut [f32],
        aim: &mut [f32],
        bre: &mut [f32],
        bim: &mut [f32],
        wr: &[f32],
        wi: &[f32],
    ) {
        use std::arch::x86_64::*;
        let len = are
            .len()
            .min(aim.len())
            .min(bre.len())
            .min(bim.len())
            .min(wr.len())
            .min(wi.len());
        let mut k = 0;
        while k + 8 <= len {
            // SAFETY: k + 8 <= len guarantees all 6 slices have >= 8 floats from k.
            unsafe {
                let ar = _mm256_loadu_ps(are.as_ptr().add(k));
                let ai = _mm256_loadu_ps(aim.as_ptr().add(k));
                let br = _mm256_loadu_ps(bre.as_ptr().add(k));
                let bi = _mm256_loadu_ps(bim.as_ptr().add(k));
                let cr = _mm256_loadu_ps(wr.as_ptr().add(k));
                let ci = _mm256_loadu_ps(wi.as_ptr().add(k));
                let tr = _mm256_fnmadd_ps(bi, ci, _mm256_mul_ps(br, cr));
                let ti = _mm256_fmadd_ps(br, ci, _mm256_mul_ps(bi, cr));
                _mm256_storeu_ps(are.as_mut_ptr().add(k), _mm256_add_ps(ar, tr));
                _mm256_storeu_ps(aim.as_mut_ptr().add(k), _mm256_add_ps(ai, ti));
                _mm256_storeu_ps(bre.as_mut_ptr().add(k), _mm256_sub_ps(ar, tr));
                _mm256_storeu_ps(bim.as_mut_ptr().add(k), _mm256_sub_ps(ai, ti));
            }
            k += 8;
        }
        while k < len {
            let (ar, ai) = (are[k], aim[k]);
            let (br, bi) = (bre[k], bim[k]);
            let (cr, ci) = (wr[k], wi[k]);
            let tr = br * cr - bi * ci;
            let ti = br * ci + bi * cr;
            are[k] = ar + tr;
            aim[k] = ai + ti;
            bre[k] = ar - tr;
            bim[k] = ai - ti;
            k += 1;
        }
    }

    #[inline(always)]
    fn fft_butterfly_block(
        are: &mut [f32],
        aim: &mut [f32],
        bre: &mut [f32],
        bim: &mut [f32],
        wr: &[f32],
        wi: &[f32],
        avx2_fma: bool,
    ) {
        #[cfg(target_arch = "x86_64")]
        if avx2_fma && are.len() >= 8 {
            // SAFETY: caller verified avx2 and fma CPU features.
            unsafe { fft_butterfly_block_avx2(are, aim, bre, bim, wr, wi) };
            return;
        }
        let _ = avx2_fma;
        let len = are
            .len()
            .min(aim.len())
            .min(bre.len())
            .min(bim.len())
            .min(wr.len())
            .min(wi.len());
        for k in 0..len {
            let (ar, ai) = (are[k], aim[k]);
            let (br, bi) = (bre[k], bim[k]);
            let (cr, ci) = (wr[k], wi[k]);
            let tr = br * cr - bi * ci;
            let ti = br * ci + bi * cr;
            are[k] = ar + tr;
            aim[k] = ai + ti;
            bre[k] = ar - tr;
            bim[k] = ai - ti;
        }
    }

    /// Per-stage contiguous twiddle slices for the split FFT below. The
    /// twiddle values are computed exactly as the tuple FFT computes them
    /// (angle 2*pi*(j*step)/N in f64, cast to f32), forward imaginary
    /// parts negated.
    struct FastPlan {
        reversed: Vec<u32>,
        starts: Vec<usize>,
        fwd_re: Vec<f32>,
        fwd_im: Vec<f32>,
        inv_im: Vec<f32>,
    }

    fn fast_plan() -> &'static FastPlan {
        static PLAN: OnceLock<FastPlan> = OnceLock::new();
        PLAN.get_or_init(|| {
            let bits = N.trailing_zeros();
            let mut starts = Vec::new();
            let mut fwd_re = Vec::new();
            let mut fwd_im = Vec::new();
            let mut inv_im = Vec::new();
            let mut len = 2usize;
            while len <= N {
                starts.push(fwd_re.len());
                let half = len / 2;
                let step = N / len;
                for j in 0..half {
                    let a = 2.0 * std::f64::consts::PI * (j * step) as f64 / N as f64;
                    let (c, s) = (a.cos() as f32, a.sin() as f32);
                    fwd_re.push(c);
                    fwd_im.push(-s);
                    inv_im.push(s);
                }
                len *= 2;
            }
            FastPlan {
                reversed: (0..N as u32)
                    .map(|i| i.reverse_bits() >> (32 - bits))
                    .collect(),
                starts,
                fwd_re,
                fwd_im,
                inv_im,
            }
        })
    }

    /// In-place radix-2 DIT FFT over split real/imaginary arrays
    /// (unnormalized both ways), with explicit AVX2+FMA butterflies on
    /// x86_64 when avx2_fma holds.
    fn fft_fast(re: &mut [f32; N], im: &mut [f32; N], inverse: bool, avx2_fma: bool) {
        let plan = fast_plan();
        for i in 0..N {
            let j = plan.reversed[i] as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        for (stage, &off) in plan.starts.iter().enumerate() {
            let len = 2usize << stage;
            let half = len / 2;
            let wr = &plan.fwd_re[off..off + half];
            let wi = if inverse {
                &plan.inv_im[off..off + half]
            } else {
                &plan.fwd_im[off..off + half]
            };
            for (rc, ic) in re.chunks_exact_mut(len).zip(im.chunks_exact_mut(len)) {
                let (are, bre) = rc.split_at_mut(half);
                let (aim, bim) = ic.split_at_mut(half);
                fft_butterfly_block(are, aim, bre, bim, wr, wi, avx2_fma);
            }
        }
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2,fma")]
    unsafe fn accumulate_avx2(
        ring: &[SimdBlock],
        ir: &[SimdBlock],
        pairs: &[(usize, usize)],
        acc: &mut [SimdBlock; CHUNKS],
    ) {
        use std::arch::x86_64::*;
        let mut idx = 0usize;
        let mut first = true;
        // 4-partition register-blocked accumulation: loads/stores acc once
        // every 4 active partitions while keeping all 6 YMM temporaries in registers.
        while idx + 4 <= pairs.len() {
            let (r0, k0) = pairs[idx];
            let (r1, k1) = pairs[idx + 1];
            let (r2, k2) = pairs[idx + 2];
            let (r3, k3) = pairs[idx + 3];
            let acc_ptr = acc.as_mut_ptr();
            let ring_ptr = ring.as_ptr();
            let ir_ptr = ir.as_ptr();
            for c in 0..CHUNKS {
                // SAFETY: each pair offset is a valid partition base (p * PART_STRIDE)
                // with at least CHUNKS blocks, and SimdBlock is 64-byte aligned.
                unsafe {
                    let (mut ar, mut ai) = if first {
                        (_mm256_setzero_ps(), _mm256_setzero_ps())
                    } else {
                        let a = acc_ptr.add(c);
                        (_mm256_load_ps((*a).re.as_ptr()), _mm256_load_ps((*a).im.as_ptr()))
                    };

                    macro_rules! mac_pair {
                        ($r:expr, $k:expr) => {{
                            let rp = ring_ptr.add($r + c);
                            let kp = ir_ptr.add($k + c);
                            let xr = _mm256_load_ps((*rp).re.as_ptr());
                            let xi = _mm256_load_ps((*rp).im.as_ptr());
                            let hr = _mm256_load_ps((*kp).re.as_ptr());
                            let hi = _mm256_load_ps((*kp).im.as_ptr());
                            ar = _mm256_fmadd_ps(xr, hr, ar);
                            ai = _mm256_fmadd_ps(xr, hi, ai);
                            ar = _mm256_fnmadd_ps(xi, hi, ar);
                            ai = _mm256_fmadd_ps(xi, hr, ai);
                        }};
                    }

                    mac_pair!(r0, k0);
                    mac_pair!(r1, k1);
                    mac_pair!(r2, k2);
                    mac_pair!(r3, k3);

                    let a = acc_ptr.add(c);
                    _mm256_store_ps((*a).re.as_mut_ptr(), ar);
                    _mm256_store_ps((*a).im.as_mut_ptr(), ai);
                }
            }
            first = false;
            idx += 4;
        }
        // Remaining 1..=3 active partitions in one pass.
        if idx < pairs.len() {
            let rem = &pairs[idx..];
            let acc_ptr = acc.as_mut_ptr();
            let ring_ptr = ring.as_ptr();
            let ir_ptr = ir.as_ptr();
            for c in 0..CHUNKS {
                // SAFETY: all pair offsets are valid partition bases with CHUNKS blocks.
                unsafe {
                    let (mut ar, mut ai) = if first {
                        (_mm256_setzero_ps(), _mm256_setzero_ps())
                    } else {
                        let a = acc_ptr.add(c);
                        (_mm256_load_ps((*a).re.as_ptr()), _mm256_load_ps((*a).im.as_ptr()))
                    };
                    for &(r, k) in rem {
                        let rp = ring_ptr.add(r + c);
                        let kp = ir_ptr.add(k + c);
                        let xr = _mm256_load_ps((*rp).re.as_ptr());
                        let xi = _mm256_load_ps((*rp).im.as_ptr());
                        let hr = _mm256_load_ps((*kp).re.as_ptr());
                        let hi = _mm256_load_ps((*kp).im.as_ptr());
                        ar = _mm256_fmadd_ps(xr, hr, ar);
                        ai = _mm256_fmadd_ps(xr, hi, ai);
                        ar = _mm256_fnmadd_ps(xi, hi, ar);
                        ai = _mm256_fmadd_ps(xi, hr, ai);
                    }
                    let a = acc_ptr.add(c);
                    _mm256_store_ps((*a).re.as_mut_ptr(), ar);
                    _mm256_store_ps((*a).im.as_mut_ptr(), ai);
                }
            }
        }
    }

    fn accumulate_scalar(
        ring: &[SimdBlock],
        ir: &[SimdBlock],
        pairs: &[(usize, usize)],
        acc: &mut [SimdBlock; CHUNKS],
    ) {
        acc.fill(SimdBlock::ZERO);
        for &(r, k) in pairs {
            let rp = &ring[r..r + CHUNKS];
            let kp = &ir[k..k + CHUNKS];
            for c in 0..CHUNKS {
                for lane in 0..8 {
                    let xr = rp[c].re[lane];
                    let xi = rp[c].im[lane];
                    let hr = kp[c].re[lane];
                    let hi = kp[c].im[lane];
                    acc[c].re[lane] += xr * hr - xi * hi;
                    acc[c].im[lane] += xr * hi + xi * hr;
                }
            }
        }
    }

    fn accumulate_auto(
        ring: &[SimdBlock],
        ir: &[SimdBlock],
        pairs: &[(usize, usize)],
        acc: &mut [SimdBlock; CHUNKS],
        avx2_fma: bool,
    ) {
        #[cfg(target_arch = "x86_64")]
        if avx2_fma {
            // SAFETY: caller verified avx2 and fma CPU features; pair
            // offsets are valid p * PART_STRIDE bases into ring and ir.
            unsafe { accumulate_avx2(ring, ir, pairs, acc) };
            return;
        }
        let _ = avx2_fma;
        accumulate_scalar(ring, ir, pairs, acc);
    }

    /// A mono convolution: either the old scalar shape (kept verbatim
    /// below) or the AVX2+FMA shape above. The fast shape is chosen only
    /// when the LARP_DSP_AVX2 switch is on and the CPU has AVX2+FMA;
    /// 0/off, or a CPU without them, runs the scalar shape exactly.
    pub struct Convolver {
        mode: Mode,
    }

    enum Mode {
        Scalar(ScalarConv),
        Fast(FastConv),
    }

    /// The old scalar convolver, unchanged.
    struct ScalarConv {
        /// The response's partitions, `N` floats each.
        ir: Vec<f32>,
        /// The last `partitions` input spectra (bins 0..1024, interleaved),
        /// the newest at `pos`.
        ring: Vec<f32>,
        pos: usize,
        partitions: usize,
        work: Vec<C>,
        acc: Vec<C>,
    }

    /// The AVX2+FMA convolver: split spectra, 8-bin blocks, silent
    /// partitions and silent input blocks skipped.
    struct FastConv {
        ir: Vec<SimdBlock>,
        ir_nonzero: Vec<bool>,
        ring: Vec<SimdBlock>,
        ring_nonzero: Vec<bool>,
        num_partitions: usize,
        head: usize,
        active_pairs: Vec<(usize, usize)>,
        acc: Box<[SimdBlock; CHUNKS]>,
        fft_re: Box<[f32; N]>,
        fft_im: Box<[f32; N]>,
    }

    impl Convolver {
        /// From the title's impulse response; `None` if it holds no whole
        /// partition of response.
        pub fn new(ir: &[f32]) -> Option<Self> {
            Self::make(ir, super::dsp_avx2_on() && has_avx2_fma())
        }

        pub(crate) fn make(ir: &[f32], fast: bool) -> Option<Self> {
            let mut partitions = ir.len() / N;
            if partitions > 0 && ir[(partitions - 1) * N].to_bits() == MARKER {
                partitions -= 1;
            }
            if partitions == 0 {
                return None;
            }
            if fast {
                Some(Self {
                    mode: Mode::Fast(FastConv::build(ir, partitions)),
                })
            } else {
                Some(Self {
                    mode: Mode::Scalar(ScalarConv {
                        ir: ir[..partitions * N].to_vec(),
                        ring: vec![0.0; partitions * N],
                        pos: 0,
                        partitions,
                        work: vec![(0.0, 0.0); N],
                        acc: vec![(0.0, 0.0); BLOCK],
                    }),
                })
            }
        }

        /// One block: `output` is the convolution's newest 1024 samples,
        /// scaled by the gain ramping from `gains[0]` to `gains[1]`.
        pub fn process(&mut self, input: &[f32; BLOCK], gains: [f32; 2], output: &mut [f32]) {
            match &mut self.mode {
                Mode::Scalar(s) => s.process_scalar(input, gains, output),
                Mode::Fast(f) => f.process_fast(input, gains, output),
            }
        }
    }

    impl ScalarConv {
        fn process_scalar(&mut self, input: &[f32; BLOCK], gains: [f32; 2], output: &mut [f32]) {
            let fft = fft();
            let work = &mut self.work;
            // A sample that is not finite is silence: once in the spectra ring
            // it would turn every output sample to NaN for as many blocks as the
            // response has partitions.
            for (w, &x) in work[..BLOCK].iter_mut().zip(input) {
                *w = (if x.is_finite() { x } else { 0.0 }, 0.0);
            }
            work[BLOCK..].fill((0.0, 0.0));
            fft.run(work, false);
            let slot = &mut self.ring[self.pos * N..][..N];
            for (b, &(re, im)) in work[..BLOCK].iter().enumerate() {
                slot[2 * b] = re;
                slot[2 * b + 1] = im;
            }

            self.acc.fill((0.0, 0.0));
            for k in 0..self.partitions {
                let t = (self.pos + self.partitions - k) % self.partitions;
                let x = &self.ring[t * N..][..N];
                let h = &self.ir[k * N..][..N];
                for (b, acc) in self.acc.iter_mut().enumerate() {
                    let (xr, xi) = (x[2 * b], x[2 * b + 1]);
                    let (hr, hi) = (h[2 * b], h[2 * b + 1]);
                    acc.0 += xr * hr - xi * hi;
                    acc.1 += xr * hi + xi * hr;
                }
            }

            work[..BLOCK].copy_from_slice(&self.acc);
            work[BLOCK] = (0.0, 0.0);
            for b in 1..BLOCK {
                let (re, im) = self.acc[b];
                work[N - b] = (re, -im);
            }
            fft.run(work, true);

            let scale = 2.0 / N as f32;
            let [g0, g1] = gains;
            for (i, out) in output[..BLOCK].iter_mut().enumerate() {
                let g = g0 + (g1 - g0) * i as f32 / BLOCK as f32;
                *out = work[BLOCK + i].0 * scale * g;
            }
            self.pos = (self.pos + 1) % self.partitions;
        }
    }

    impl FastConv {
        fn build(ir: &[f32], num_partitions: usize) -> Self {
            let mut ir_blocks = vec![SimdBlock::ZERO; num_partitions * PART_STRIDE];
            let mut ir_nonzero = vec![false; num_partitions];
            for p in 0..num_partitions {
                let part = &ir[p * N..(p + 1) * N];
                let mut nz = false;
                for c in 0..CHUNKS {
                    for lane in 0..8 {
                        let b = c * 8 + lane;
                        let re = part[2 * b];
                        let im = part[2 * b + 1];
                        ir_blocks[p * PART_STRIDE + c].re[lane] = re;
                        ir_blocks[p * PART_STRIDE + c].im[lane] = im;
                        nz |= (re != 0.0) | (im != 0.0);
                    }
                }
                ir_nonzero[p] = nz;
            }
            Self {
                ir: ir_blocks,
                ir_nonzero,
                ring: vec![SimdBlock::ZERO; num_partitions * PART_STRIDE],
                ring_nonzero: vec![false; num_partitions],
                num_partitions,
                head: 0,
                active_pairs: Vec::with_capacity(num_partitions),
                acc: Box::new([SimdBlock::ZERO; CHUNKS]),
                fft_re: Box::new([0.0; N]),
                fft_im: Box::new([0.0; N]),
            }
        }

        fn process_fast(&mut self, input: &[f32; BLOCK], gains: [f32; 2], output: &mut [f32]) {
            let avx2_fma = has_avx2_fma();
            // A sample that is not finite is silence: once in the spectra
            // ring it would turn every output sample to NaN for as many
            // blocks as the response has partitions.
            let mut input_nonzero = false;
            for (dst, &sample) in self.fft_re[..BLOCK].iter_mut().zip(input) {
                let s = if sample.is_finite() { sample } else { 0.0 };
                input_nonzero |= s != 0.0;
                *dst = s;
            }
            let head = self.head;
            if input_nonzero {
                self.fft_re[BLOCK..].fill(0.0);
                self.fft_im.fill(0.0);
                fft_fast(&mut self.fft_re, &mut self.fft_im, false, avx2_fma);
                let dst = &mut self.ring[head * PART_STRIDE..head * PART_STRIDE + CHUNKS];
                for c in 0..CHUNKS {
                    let base = c * 8;
                    dst[c].re.copy_from_slice(&self.fft_re[base..base + 8]);
                    dst[c].im.copy_from_slice(&self.fft_im[base..base + 8]);
                }
                self.ring_nonzero[head] = true;
            } else {
                // Zero spectrum: clear the slot and skip its FFT. The flag
                // alone would do, since stale blocks are never read.
                self.ring[head * PART_STRIDE..head * PART_STRIDE + CHUNKS]
                    .fill(SimdBlock::ZERO);
                self.ring_nonzero[head] = false;
            }

            self.active_pairs.clear();
            for k in 0..self.num_partitions {
                let r = if head >= k {
                    head - k
                } else {
                    head + self.num_partitions - k
                };
                if self.ring_nonzero[r] && self.ir_nonzero[k] {
                    self.active_pairs.push((r * PART_STRIDE, k * PART_STRIDE));
                }
            }
            // Advance before any shortcut below, so silence still moves
            // the ring exactly as the scalar shape does.
            self.head = if head + 1 == self.num_partitions {
                0
            } else {
                head + 1
            };

            if self.active_pairs.is_empty() {
                self.acc.fill(SimdBlock::ZERO);
            } else {
                accumulate_auto(
                    &self.ring,
                    &self.ir,
                    &self.active_pairs,
                    &mut self.acc,
                    avx2_fma,
                );
            }
            for c in 0..CHUNKS {
                let base = c * 8;
                self.fft_re[base..base + 8].copy_from_slice(&self.acc[c].re);
                self.fft_im[base..base + 8].copy_from_slice(&self.acc[c].im);
            }

            self.fft_re[BLOCK] = 0.0;
            self.fft_im[BLOCK] = 0.0;
            for b in 1..BLOCK {
                self.fft_re[N - b] = self.fft_re[b];
                self.fft_im[N - b] = -self.fft_im[b];
            }
            fft_fast(&mut self.fft_re, &mut self.fft_im, true, avx2_fma);

            let scale = 2.0 / N as f32;
            let [g0, g1] = gains;
            for (i, out) in output[..BLOCK].iter_mut().enumerate() {
                let g = g0 + (g1 - g0) * i as f32 / BLOCK as f32;
                *out = self.fft_re[BLOCK + i] * scale * g;
            }
        }
    }

    #[cfg(test)]
    mod fast_tests {
        use super::*;

        fn vals() -> ([f32; 16], [f32; 16]) {
            let mut a = [0.0f32; 16];
            let mut b = [0.0f32; 16];
            for (i, (x, y)) in a.iter_mut().zip(&mut b).enumerate() {
                *x = i as f32 * 0.07 - 0.4;
                *y = 0.03 * i as f32 - 0.2;
            }
            (a, b)
        }

        #[test]
        fn fft_fast_matches_tuple_fft() {
            for inverse in [false, true] {
                let mut re = [0.0f32; N];
                let mut im = [0.0f32; N];
                for i in 0..N {
                    re[i] = ((i * 37) % 101) as f32 * 0.001 - 0.05;
                    im[i] = ((i * 53) % 89) as f32 * 0.001 - 0.04;
                }
                let mut buf: Vec<C> = re.iter().zip(&im).map(|(&r, &i)| (r, i)).collect();
                fft().run(&mut buf, inverse);
                let (mut re2, mut im2) = (re, im);
                fft_fast(&mut re2, &mut im2, inverse, false);
                for i in 0..N {
                    assert!(
                        (buf[i].0 - re2[i]).abs() <= 1e-4,
                        "inverse {inverse} re[{i}]: {} vs {}",
                        buf[i].0,
                        re2[i]
                    );
                    assert!(
                        (buf[i].1 - im2[i]).abs() <= 1e-4,
                        "inverse {inverse} im[{i}]: {} vs {}",
                        buf[i].1,
                        im2[i]
                    );
                }
            }
        }

        #[cfg(target_arch = "x86_64")]
        #[test]
        fn butterfly_avx2_matches_scalar() {
            if !has_avx2_fma() {
                return;
            }
            let n = 13usize;
            let (base_a, _base_w) = vals();
            let init = |seed: f32| -> Vec<f32> {
                (0..n).map(|i| base_a[i] * 0.5 + seed + i as f32 * 0.01).collect()
            };
            let (mut a1, mut a2) = (init(0.0), init(0.0));
            let (mut b1, mut b2) = (init(0.31), init(0.31));
            let (mut c1, mut c2) = (init(0.11), init(0.11));
            let (mut d1, mut d2) = (init(-0.07), init(-0.07));
            let wr = init(0.05);
            let wi = init(-0.13);
            fft_butterfly_block(&mut a1, &mut c1, &mut b1, &mut d1, &wr, &wi, false);
            fft_butterfly_block(&mut a2, &mut c2, &mut b2, &mut d2, &wr, &wi, true);
            for i in 0..n {
                for (x, y) in [(a1[i], a2[i]), (b1[i], b2[i]), (c1[i], c2[i]), (d1[i], d2[i])] {
                    assert!(
                        (x - y).abs() <= 1e-6,
                        "lane {i}: {x} vs {y}"
                    );
                }
            }
        }

        #[cfg(target_arch = "x86_64")]
        #[test]
        fn accumulate_avx2_matches_scalar() {
            if !has_avx2_fma() {
                return;
            }
            let fill = |seed: f32| -> Vec<SimdBlock> {
                let mut v = vec![SimdBlock::ZERO; 3 * PART_STRIDE];
                for (idx, blk) in v.iter_mut().enumerate() {
                    for lane in 0..8 {
                        blk.re[lane] = ((idx * 8 + lane) as f32 * 0.013 + seed).fract() - 0.5;
                        blk.im[lane] = ((idx + lane * 3) as f32 * 0.007 + seed).fract() - 0.3;
                    }
                }
                v
            };
            let ring = fill(0.1);
            let ir = fill(0.4);
            let pairs = [
                (0, 0),
                (PART_STRIDE, 2 * PART_STRIDE),
                (2 * PART_STRIDE, PART_STRIDE),
                (0, PART_STRIDE),
                (PART_STRIDE, 0),
            ];
            let mut acc_s = [SimdBlock::ZERO; CHUNKS];
            let mut acc_a = [SimdBlock::ZERO; CHUNKS];
            accumulate_scalar(&ring, &ir, &pairs, &mut acc_s);
            // SAFETY: has_avx2_fma() held above; offsets are partition bases.
            unsafe { accumulate_avx2(&ring, &ir, &pairs, &mut acc_a) };
            for c in 0..CHUNKS {
                for lane in 0..8 {
                    assert!(
                        (acc_s[c].re[lane] - acc_a[c].re[lane]).abs() <= 1e-5,
                        "re chunk {c} lane {lane}"
                    );
                    assert!(
                        (acc_s[c].im[lane] - acc_a[c].im[lane]).abs() <= 1e-5,
                        "im chunk {c} lane {lane}"
                    );
                }
            }
        }
    }
}

/// One block of work.
#[repr(C)]
pub struct Command {
    gains: [f32; 2],
    input: *const f32,
    output: *mut f32,
    reserved: u64,
}

pub extern "system" fn XDspConnectWithMaximumStreamLimit(
    base: *mut c_void,
    base_length: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    out: *mut *mut Dsp,
) -> HRESULT {
    if base.is_null()
        || !(0x1_0000..=0x1F40_0000).contains(&base_length)
        || ir_seconds > 0x80
        || max_streams > 0x100
        || max_channels > 2
    {
        return E_INVALIDARG;
    }
    if out.is_null() {
        return E_POINTER;
    }
    tracing::debug!(
        base_length,
        ir_seconds,
        max_streams,
        max_channels,
        "audio DSP: connected"
    );
    let dsp = Box::new(Dsp {
        max_streams,
        active: Mutex::new(0),
    });
    // SAFETY: checked non-null.
    unsafe { out.write(Box::into_raw(dsp)) };
    S_OK
}

pub extern "system" fn XDspDisconnect(dsp: *mut Dsp) -> HRESULT {
    if dsp.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspConnectWithMaximumStreamLimit`; disconnected
    // once, after its streams.
    drop(unsafe { Box::from_raw(dsp) });
    S_OK
}

fn valid(desc: &StreamDesc) -> bool {
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    let shape = if kind == CONVOLUTION {
        (1..=2).contains(&channels)
            && matches!(frames, 0x200 | 0x400)
            && options & NOT_FOR_CONVOLUTION == 0
    } else {
        channels == 1 && matches!(frames, 0x200 | 0x400 | 0x800)
    };
    shape && (options & STEREO_OPTIONS == 0 || channels == 2)
}

pub extern "system" fn XDspActivate(
    dsp: *mut Dsp,
    desc: *const StreamDesc,
    status: *mut *const Status,
    stream: *mut *mut Stream,
) -> HRESULT {
    if status.is_null() || stream.is_null() {
        return E_POINTER;
    }
    if dsp.is_null() || desc.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: checked non-null; the title passes its description.
    let desc = unsafe { &*desc };
    if !valid(desc) {
        return E_INVALIDARG;
    }
    let (kind, options, frames, channels) = (desc.kind, desc.options, desc.frames, desc.channels);
    tracing::trace!(
        kind,
        options,
        frames,
        channels,
        "audio DSP stream: activated"
    );
    {
        // SAFETY: a connection from `XDspConnectWithMaximumStreamLimit`.
        let dsp = unsafe { &*dsp };
        let mut active = dsp.active.lock().unwrap_or_else(|e| e.into_inner());
        if *active >= dsp.max_streams {
            return E_OUTOFMEMORY;
        }
        *active += 1;
    }
    // `LARP_AUDIO_REVERB=0`: the convolutions are wet only, so silence takes the reverb out.
    let conv = if super::audio::reverb() && kind == CONVOLUTION && channels == 1 && frames == conv::BLOCK as u32 {
        let (ir, ir_floats) = (desc.ir, desc.ir_floats);
        // SAFETY: the title's impulse response, `ir_floats` floats, read
        // (copied) here at activation as the hardware takes it.
        let ir = ir_readable(ir.is_null(), ir_floats, ir_bound_on())
            .then(|| unsafe { std::slice::from_raw_parts(ir, ir_floats as usize) });
        ir.and_then(conv::Convolver::new)
    } else {
        None
    };
    let new = Box::new(Stream {
        dsp,
        conv,
        frames: desc.frames,
        channels: desc.channels,
        status: Box::new(Status {
            submitted: 0,
            completed: 0,
            reserved: 0,
            result: S_OK,
        }),
    });
    // SAFETY: checked non-null.
    unsafe {
        status.write(&*new.status);
        stream.write(Box::into_raw(new));
    }
    S_OK
}

pub extern "system" fn XDspDeactivate(stream: *mut Stream) -> HRESULT {
    if stream.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: made by `XDspActivate`; deactivated once.
    let stream = unsafe { Box::from_raw(stream) };
    // SAFETY: the connection outlives its streams.
    let dsp = unsafe { &*stream.dsp };
    *dsp.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
    S_OK
}

/// Completes the command at once: a mono 1024-frame convolution's output is
/// computed ([`conv`]); any other stream's is silence.
pub extern "system" fn XDspSubmitCommand(
    stream: *mut Stream,
    command: *const Command,
    ticket: *mut u32,
) -> HRESULT {
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    super::audio::title_audio_work();
    // SAFETY: a stream from `XDspActivate`, the title's command.
    let (stream, command) = unsafe { (&mut *stream, &*command) };
    if !command.output.is_null() {
        if let (Some(c), false) = (stream.conv.as_mut(), command.input.is_null()) {
            // SAFETY: the title's input and output buffers each hold one
            // block of the stream (1024 mono frames) and are apart.
            let (input, output) = unsafe {
                (
                    &*command.input.cast::<[f32; conv::BLOCK]>(),
                    std::slice::from_raw_parts_mut(command.output, conv::BLOCK),
                )
            };
            c.process(input, command.gains, output);
        } else {
            let samples = (stream.frames * stream.channels) as usize;
            // SAFETY: the title's output buffer holds one block of the stream.
            unsafe { std::ptr::write_bytes(command.output, 0, samples) };
        }
    }
    // The output is written before the status says the command completed.
    std::sync::atomic::fence(std::sync::atomic::Ordering::Release);
    let status = &mut *stream.status;
    let next = status.submitted.wrapping_add(1);
    // SAFETY: the status block is read by title code on other threads.
    unsafe {
        std::ptr::write_volatile(&mut status.submitted, next);
        std::ptr::write_volatile(&mut status.result, S_OK);
        std::ptr::write_volatile(&mut status.completed, next);
    }
    if !ticket.is_null() {
        // SAFETY: optional out parameter.
        unsafe { ticket.write(next) };
    }
    S_OK
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "dsp",
        dlls: &["chad.dll"],
        exports: vec![
            hle_export!(XDspConnectWithMaximumStreamLimit),
            hle_export!(XDspDisconnect),
            hle_export!(XDspActivate),
            hle_export!(XDspDeactivate),
            hle_export!(XDspSubmitCommand),
        ],
    }
}

/// At most this many floats of an impulse response are read. The size comes
/// from the title's description: a wrong one would read past the response,
/// as far as 16 GiB on, on the title's mixing thread. ReVIctory/VIctory-xmem
/// measured the title's longest response at 243,712 floats (2.5 s); this is
/// 5.4 s at 48 kHz.
const MAX_IR_FLOATS: u32 = 0x8_0000;

/// `LARP_DSP_AVX2` (default on, `0` or `off` restores the old scalar
/// convolution and FFT exactly): when the CPU has AVX2+FMA, the
/// convolution reverb and its FFT use AVX2 butterflies and a
/// 4-partition blocked multiply-accumulate, with the scalar shape as
/// fallback on CPUs without them. Source: VODKA pull request 2866
/// (OrangeCrane1738), adapted to this tree's older interleaved
/// convolver shape (the scalar shape is kept verbatim for off).
fn dsp_avx2_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSP_AVX2"))
}

/// `LARP_DSP_IR_BOUND` (default on, `0` or `off` restores): an impulse
/// response over [`MAX_IR_FLOATS`] is not read, so the stream is not
/// convolved. Source: VIctory-xmem 7120e7a (nightvertex), GPL-3.0.
fn ir_bound_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| larp_core::switch_on("LARP_DSP_IR_BOUND"))
}

/// Whether the response a description names is read: not null, not empty and,
/// with `bounded`, not over [`MAX_IR_FLOATS`].
fn ir_readable(null: bool, floats: u32, bounded: bool) -> bool {
    !null && floats != 0 && (!bounded || floats <= MAX_IR_FLOATS)
}

#[cfg(test)]
mod tests {
    use super::conv::{BLOCK, Convolver};

    /// A sample that is not finite must not reach the ring of spectra: one
    /// would poison every output sample for as many blocks as the response
    /// has partitions.
    #[test]
    fn non_finite_input_is_silence() {
        let mut ir = vec![0.0f32; 2 * 2 * BLOCK];
        ir[2 * 4] = 1.0;
        ir[2 * BLOCK + 2 * 7] = 0.5;
        let mut dirty = Convolver::new(&ir).unwrap();
        let mut clean = Convolver::new(&ir).unwrap();

        let mut input = [0.0f32; BLOCK];
        input[0] = 1.0;
        input[100] = 0.25;
        let mut bad = input;
        bad[7] = f32::NAN;
        bad[8] = f32::INFINITY;
        bad[9] = f32::NEG_INFINITY;
        let zeros = [0.0f32; BLOCK];
        let (mut a, mut b) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        // The block itself, then the blocks it stays in (the ring, for the
        // second partition).
        let blocks: [(&[f32; BLOCK], &[f32; BLOCK]); 4] =
            [(&bad, &input), (&zeros, &zeros), (&zeros, &zeros), (&zeros, &zeros)];
        for (block, (d, c)) in blocks.into_iter().enumerate() {
            dirty.process(d, [1.0, 1.0], &mut a);
            clean.process(c, [1.0, 1.0], &mut b);
            assert!(a.iter().all(|s| s.is_finite()), "block {block}: not finite");
            assert_eq!(a, b, "block {block}");
        }
    }
}

#[cfg(test)]
mod fast_conv_tests {
    use super::conv::{BLOCK, Convolver};

    /// The AVX2 shape computes the same convolution as the scalar shape,
    /// across partition counts, silent partitions, silent blocks and
    /// non-finite input (FMA changes rounding, so compare with tolerance).
    #[test]
    fn fast_convolver_matches_scalar() {
        let mut seed = 0x1234_5678_9abc_def0u64;
        let mut next_f32 = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 40) as u32 as f32 / (1u32 << 24) as f32) * 0.25 - 0.125
        };
        for &parts in &[1usize, 2, 3, 4, 5, 7, 13] {
            let mut ir = vec![0.0f32; 2 * BLOCK * parts];
            for p in 0..parts {
                // Leave every 3rd partition silent to test silent-IR skipping.
                if p % 3 == 2 && parts > 2 {
                    continue;
                }
                for v in &mut ir[p * 2 * BLOCK..(p + 1) * 2 * BLOCK] {
                    *v = next_f32();
                }
            }
            let mut fast = Convolver::make(&ir, true).unwrap();
            let mut slow = Convolver::make(&ir, false).unwrap();
            let blocks = parts * 2 + 3;
            for blk in 0..blocks {
                let mut input = [0.0f32; BLOCK];
                if blk == 1 {
                    for (i, s) in input.iter_mut().enumerate() {
                        *s = match i % 17 {
                            0 => f32::NAN,
                            1 => f32::INFINITY,
                            2 => f32::NEG_INFINITY,
                            _ => next_f32(),
                        };
                    }
                } else if blk != 0 && blk != parts + 1 {
                    for s in &mut input {
                        *s = next_f32();
                    }
                }
                let gains = [0.4 + 0.05 * (blk % 5) as f32, 0.9 - 0.03 * (blk % 4) as f32];
                let (mut a, mut b) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
                fast.process(&input, gains, &mut a);
                slow.process(&input, gains, &mut b);
                for (i, (x, y)) in a.iter().zip(&b).enumerate() {
                    assert!(x.is_finite(), "parts {parts} block {blk} sample {i}");
                    assert!(
                        (x - y).abs() <= 1e-4 + 1e-4 * y.abs(),
                        "parts {parts} block {blk} sample {i}: {x} vs {y}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn a_response_is_read_only_within_its_bound() {
    assert!(ir_readable(false, MAX_IR_FLOATS, true));
    assert!(!ir_readable(false, MAX_IR_FLOATS + 1, true));
    assert!(ir_readable(false, MAX_IR_FLOATS + 1, false));
    assert!(!ir_readable(true, 0x800, true));
    assert!(!ir_readable(false, 0, true));
}
