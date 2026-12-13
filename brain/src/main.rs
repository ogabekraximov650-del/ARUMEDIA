use std::fs;
use std::time::Instant;

struct Rng(u64);

impl Rng {
    fn new(s: u64) -> Self {
        Rng(s.wrapping_mul(0x9E3779B97F4A7C15) | 1)
    }
    fn u32(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
    fn f(&mut self) -> f32 {
        (self.u32() >> 8) as f32 / 16_777_216.0
    }
    fn range(&mut self, n: usize) -> usize {
        (self.u32() as usize) % n
    }
    fn normal(&mut self) -> f32 {
        let u1 = self.f().max(1e-7);
        let u2 = self.f();
        (-2.0 * u1.ln()).sqrt() * (6.283_185_5 * u2).cos()
    }
}

fn act_kind() -> u8 {
    static A: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *A.get_or_init(|| match std::env::var("BRN_ACT").as_deref() {
        Ok("relu") => 1,
        Ok("linear") => 2,
        _ => 0,
    })
}

fn act(x: f32) -> f32 {
    match act_kind() {
        1 => {
            if x > 0.0 {
                x
            } else {
                0.0
            }
        }
        2 => x,
        _ => {
            let c = 0.797_884_6f32;
            let x3 = x * x * x;
            0.5 * x * (1.0 + (c * (x + 0.044_715 * x3)).tanh())
        }
    }
}

fn act_bwd(x: f32) -> f32 {
    match act_kind() {
        1 => {
            if x > 0.0 {
                1.0
            } else {
                0.0
            }
        }
        2 => 1.0,
        _ => {
            let c = 0.797_884_6f32;
            let x3 = x * x * x;
            let t = (c * (x + 0.044_715 * x3)).tanh();
            0.5 * (1.0 + t) + 0.5 * x * (1.0 - t * t) * c * (1.0 + 3.0 * 0.044_715 * x * x)
        }
    }
}

fn nthreads() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        std::env::var("BRN_THREADS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|v| v.get())
                    .unwrap_or(1)
            })
    })
}

fn linear(x: &[f32], m: usize, k: usize, wt: &[f32], n: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; m * n];
    let nt = nthreads().min(m);
    if nt > 1 && m * k * n >= 300_000 {
        let rows = (m + nt - 1) / nt;
        std::thread::scope(|sc| {
            for (ci, chunk) in out.chunks_mut(rows * n).enumerate() {
                let xc = &x[ci * rows * k..];
                let mrows = chunk.len() / n;
                sc.spawn(move || {
                    for i in 0..mrows {
                        let xi = &xc[i * k..i * k + k];
                        for j in 0..n {
                            let wj = &wt[j * k..j * k + k];
                            let mut acc = 0.0f32;
                            for t in 0..k {
                                acc += xi[t] * wj[t];
                            }
                            chunk[i * n + j] = acc;
                        }
                    }
                });
            }
        });
        return out;
    }
    for i in 0..m {
        let xi = &x[i * k..i * k + k];
        for j in 0..n {
            let wj = &wt[j * k..j * k + k];
            let mut s = 0.0f32;
            for t in 0..k {
                s += xi[t] * wj[t];
            }
            out[i * n + j] = s;
        }
    }
    out
}

fn linear_dx(dout: &[f32], m: usize, k: usize, wt: &[f32], n: usize) -> Vec<f32> {
    let mut dx = vec![0.0f32; m * k];
    let nt = nthreads().min(m);
    if nt > 1 && m * k * n >= 300_000 {
        let rows = (m + nt - 1) / nt;
        std::thread::scope(|sc| {
            for (ci, chunk) in dx.chunks_mut(rows * k).enumerate() {
                let dc = &dout[ci * rows * n..];
                let mrows = chunk.len() / k;
                sc.spawn(move || {
                    for i in 0..mrows {
                        for j in 0..n {
                            let g = dc[i * n + j];
                            if g == 0.0 {
                                continue;
                            }
                            let wj = &wt[j * k..j * k + k];
                            let dxi = &mut chunk[i * k..i * k + k];
                            for t in 0..k {
                                dxi[t] += g * wj[t];
                            }
                        }
                    }
                });
            }
        });
        return dx;
    }
    for i in 0..m {
        for j in 0..n {
            let g = dout[i * n + j];
            if g == 0.0 {
                continue;
            }
            let wj = &wt[j * k..j * k + k];
            let dxi = &mut dx[i * k..i * k + k];
            for t in 0..k {
                dxi[t] += g * wj[t];
            }
        }
    }
    dx
}

fn linear_dw(x: &[f32], dout: &[f32], m: usize, k: usize, n: usize, dwt: &mut [f32]) {
    let nt = nthreads().min(n);
    if nt > 1 && m * k * n >= 300_000 {
        let cols = (n + nt - 1) / nt;
        std::thread::scope(|sc| {
            for (cj, chunk) in dwt.chunks_mut(cols * k).enumerate() {
                let ncols = chunk.len() / k;
                sc.spawn(move || {
                    for i in 0..m {
                        let xi = &x[i * k..i * k + k];
                        for jj in 0..ncols {
                            let j = cj * cols + jj;
                            let g = dout[i * n + j];
                            if g == 0.0 {
                                continue;
                            }
                            let wj = &mut chunk[jj * k..jj * k + k];
                            for t in 0..k {
                                wj[t] += g * xi[t];
                            }
                        }
                    }
                });
            }
        });
        return;
    }
    for i in 0..m {
        for j in 0..n {
            let g = dout[i * n + j];
            if g == 0.0 {
                continue;
            }
            let xi = &x[i * k..i * k + k];
            let wj = &mut dwt[j * k..j * k + k];
            for t in 0..k {
                wj[t] += g * xi[t];
            }
        }
    }
}

fn rmsnorm(x: &[f32], g: &[f32], m: usize, d: usize) -> (Vec<f32>, Vec<f32>) {
    let mut y = vec![0.0f32; m * d];
    let mut rstd = vec![0.0f32; m];
    for i in 0..m {
        let mut ss = 0.0f32;
        for t in 0..d {
            ss += x[i * d + t] * x[i * d + t];
        }
        let r = 1.0 / (ss / d as f32 + 1e-6).sqrt();
        rstd[i] = r;
        for t in 0..d {
            y[i * d + t] = x[i * d + t] * r * g[t];
        }
    }
    (y, rstd)
}

fn rmsnorm_bwd(
    dy: &[f32],
    x: &[f32],
    g: &[f32],
    rstd: &[f32],
    m: usize,
    d: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut dx = vec![0.0f32; m * d];
    let mut dg = vec![0.0f32; d];
    let mut t1 = vec![0.0f32; d];
    for i in 0..m {
        for t in 0..d {
            t1[t] = dy[i * d + t] * g[t];
            dg[t] += dy[i * d + t] * x[i * d + t] * rstd[i];
        }
        let mut dot = 0.0f32;
        for t in 0..d {
            dot += t1[t] * x[i * d + t];
        }
        let r = rstd[i];
        for t in 0..d {
            dx[i * d + t] = r * t1[t] - x[i * d + t] * dot * r * r * r / d as f32;
        }
    }
    (dx, dg)
}

#[derive(Clone)]
struct Cfg {
    v: usize,
    d: usize,
    l: usize,
    hd: usize,
}

#[derive(Clone)]
struct P {
    emb: Vec<f32>,
    pos: Vec<f32>,
    wq: Vec<f32>,
    wk: Vec<f32>,
    wv: Vec<f32>,
    wo: Vec<f32>,
    w1: Vec<f32>,
    w2: Vec<f32>,
    g1: Vec<f32>,
    g2: Vec<f32>,
}

impl P {
    fn zeros(c: &Cfg) -> Self {
        P {
            emb: vec![0.0; c.v * c.d],
            pos: vec![0.0; c.l * c.d],
            wq: vec![0.0; c.d * c.d],
            wk: vec![0.0; c.d * c.d],
            wv: vec![0.0; c.d * c.d],
            wo: vec![0.0; c.d * c.d],
            w1: vec![0.0; c.hd * c.d],
            w2: vec![0.0; c.d * c.hd],
            g1: vec![1.0; c.d],
            g2: vec![1.0; c.d],
        }
    }

    fn init(c: &Cfg, r: &mut Rng) -> Self {
        let mut p = P::zeros(c);
        let s_emb = 0.02f32;
        let s_att = 1.0 / (c.d as f32).sqrt();
        let s_mlp = 1.0 / (c.d as f32).sqrt();
        for x in p.emb.iter_mut() {
            *x = r.normal() * s_emb;
        }
        for x in p.pos.iter_mut() {
            *x = r.normal() * 0.01;
        }
        for v in [&mut p.wq, &mut p.wk, &mut p.wv, &mut p.wo] {
            for x in v.iter_mut() {
                *x = r.normal() * s_att;
            }
        }
        for x in p.w1.iter_mut() {
            *x = r.normal() * s_mlp;
        }
        for x in p.w2.iter_mut() {
            *x = r.normal() * 0.5 / (c.hd as f32).sqrt();
        }
        p
    }

    fn zip_mut(&mut self, o: &mut Self, mut f: impl FnMut(&mut Vec<f32>, &mut Vec<f32>)) {
        f(&mut self.emb, &mut o.emb);
        f(&mut self.pos, &mut o.pos);
        f(&mut self.wq, &mut o.wq);
        f(&mut self.wk, &mut o.wk);
        f(&mut self.wv, &mut o.wv);
        f(&mut self.wo, &mut o.wo);
        f(&mut self.w1, &mut o.w1);
        f(&mut self.w2, &mut o.w2);
        f(&mut self.g1, &mut o.g1);
        f(&mut self.g2, &mut o.g2);
    }

    fn zip(&self, o: &Self, mut f: impl FnMut(&Vec<f32>, &Vec<f32>)) {
        f(&self.emb, &o.emb);
        f(&self.pos, &o.pos);
        f(&self.wq, &o.wq);
        f(&self.wk, &o.wk);
        f(&self.wv, &o.wv);
        f(&self.wo, &o.wo);
        f(&self.w1, &o.w1);
        f(&self.w2, &o.w2);
        f(&self.g1, &o.g1);
        f(&self.g2, &o.g2);
    }

    fn zero(&mut self, name: &str) {
        let mut z = |v: &mut Vec<f32>| {
            for x in v.iter_mut() {
                *x = 0.0;
            }
        };
        match name {
            "emb" => z(&mut self.emb),
            "pos" => z(&mut self.pos),
            "wq" => z(&mut self.wq),
            "wk" => z(&mut self.wk),
            "wv" => z(&mut self.wv),
            "wo" => z(&mut self.wo),
            "w1" => z(&mut self.w1),
            "w2" => z(&mut self.w2),
            _ => {}
        }
    }

    fn flat(&self) -> Vec<f32> {
        let mut v = Vec::new();
        for w in [
            &self.emb, &self.pos, &self.wq, &self.wk, &self.wv, &self.wo, &self.w1, &self.w2,
            &self.g1, &self.g2,
        ] {
            v.extend_from_slice(w);
        }
        v
    }

    fn set_flat(&mut self, data: &[f32]) {
        let mut off = 0usize;
        let mut all: Vec<&mut Vec<f32>> = vec![
            &mut self.emb,
            &mut self.pos,
            &mut self.wq,
            &mut self.wk,
            &mut self.wv,
            &mut self.wo,
            &mut self.w1,
            &mut self.w2,
            &mut self.g1,
            &mut self.g2,
        ];
        for w in all.iter_mut() {
            let n = w.len();
            w.copy_from_slice(&data[off..off + n]);
            off += n;
        }
    }

    fn len(&self) -> usize {
        self.emb.len()
            + self.pos.len()
            + self.wq.len()
            + self.wk.len()
            + self.wv.len()
            + self.wo.len()
            + self.w1.len()
            + self.w2.len()
            + self.g1.len()
            + self.g2.len()
    }
}

struct Cache {
    x: Vec<usize>,
    h: Vec<f32>,
    q: Vec<f32>,
    k: Vec<f32>,
    v: Vec<f32>,
    pmat: Vec<f32>,
    a: Vec<f32>,
    x1: Vec<f32>,
    n1: Vec<f32>,
    r1: Vec<f32>,
    pre: Vec<f32>,
    m: Vec<f32>,
    y2: Vec<f32>,
    x2: Vec<f32>,
    n2: Vec<f32>,
    r2: Vec<f32>,
    probs: Vec<f32>,
    loss: f32,
}

const IGN: usize = usize::MAX;

fn forward(c: &Cfg, p: &P, x: &[usize], y: &[usize]) -> Cache {
    let l = x.len();
    let (d, v, hd) = (c.d, c.v, c.hd);
    assert!(l <= c.l, "kontekst c.l dan uzun");
    let mut h = vec![0.0f32; l * d];
    for i in 0..l {
        for t in 0..d {
            h[i * d + t] = p.emb[x[i] * d + t] + p.pos[i * d + t];
        }
    }
    let q = linear(&h, l, d, &p.wq, d);
    let k = linear(&h, l, d, &p.wk, d);
    let vv = linear(&h, l, d, &p.wv, d);
    let scale = 1.0 / (d as f32).sqrt();
    let mut pmat = vec![0.0f32; l * l];
    let mut a = vec![0.0f32; l * d];
    let mut s = vec![0.0f32; l];
    for i in 0..l {
        let mut mx = f32::NEG_INFINITY;
        for j in 0..=i {
            let mut acc = 0.0f32;
            for t in 0..d {
                acc += q[i * d + t] * k[j * d + t];
            }
            s[j] = acc * scale;
            if s[j] > mx {
                mx = s[j];
            }
        }
        let mut sum = 0.0f32;
        for j in 0..=i {
            s[j] = (s[j] - mx).exp();
            sum += s[j];
        }
        for j in 0..=i {
            let pij = s[j] / sum;
            pmat[i * l + j] = pij;
            for t in 0..d {
                a[i * d + t] += pij * vv[j * d + t];
            }
        }
    }
    let o = linear(&a, l, d, &p.wo, d);
    let mut x1 = vec![0.0f32; l * d];
    for i in 0..l * d {
        x1[i] = h[i] + o[i];
    }
    let (n1, r1) = rmsnorm(&x1, &p.g1, l, d);
    let pre = linear(&n1, l, d, &p.w1, hd);
    let mut m = vec![0.0f32; l * hd];
    for i in 0..l * hd {
        m[i] = act(pre[i]);
    }
    let y2 = linear(&m, l, hd, &p.w2, d);
    let mut x2 = vec![0.0f32; l * d];
    for i in 0..l * d {
        x2[i] = n1[i] + y2[i];
    }
    let (n2, r2) = rmsnorm(&x2, &p.g2, l, d);
    let logits = linear(&n2, l, d, &p.emb, v);
    let mut probs = vec![0.0f32; l * v];
    let mut loss = 0.0f32;
    for i in 0..l {
        let mut mx = f32::NEG_INFINITY;
        for j in 0..v {
            let z = logits[i * v + j];
            if z > mx {
                mx = z;
            }
        }
        let mut sum = 0.0f32;
        for j in 0..v {
            let e = (logits[i * v + j] - mx).exp();
            probs[i * v + j] = e;
            sum += e;
        }
        for j in 0..v {
            probs[i * v + j] /= sum;
        }
        if y[i] != IGN {
            loss += -(probs[i * v + y[i]].max(1e-9)).ln();
        }
    }
    Cache {
        x: x.to_vec(),
        h,
        q,
        k,
        v: vv,
        pmat,
        a,
        x1,
        n1,
        r1,
        pre,
        m,
        y2,
        x2,
        n2,
        r2,
        probs,
        loss: loss / l as f32,
    }
}

fn backward(c: &Cfg, p: &P, cache: &Cache, y: &[usize]) -> P {
    let l = cache.x.len();
    let (d, v, hd) = (c.d, c.v, c.hd);
    let mut g = P::zeros(c);
    let mut dlogits = vec![0.0f32; l * v];
    let inv = 1.0 / l as f32;
    for i in 0..l {
        if y[i] == IGN {
            continue;
        }
        for j in 0..v {
            let mut d_ = cache.probs[i * v + j];
            if j == y[i] {
                d_ -= 1.0;
            }
            dlogits[i * v + j] = d_ * inv;
        }
    }
    let dn2 = linear_dx(&dlogits, l, d, &p.emb, v);
    linear_dw(&cache.n2, &dlogits, l, d, v, &mut g.emb);

    let (dx2, dg2) = rmsnorm_bwd(&dn2, &cache.x2, &p.g2, &cache.r2, l, d);
    g.g2 = dg2;
    let mut dn1 = dx2.clone();
    linear_dw(&cache.m, &dx2, l, hd, d, &mut g.w2);
    let dm = linear_dx(&dx2, l, hd, &p.w2, d);
    let mut dpre = vec![0.0f32; l * hd];
    for i in 0..l * hd {
        dpre[i] = dm[i] * act_bwd(cache.pre[i]);
    }
    linear_dw(&cache.n1, &dpre, l, d, hd, &mut g.w1);
    let dn1b = linear_dx(&dpre, l, d, &p.w1, hd);
    for i in 0..l * d {
        dn1[i] += dn1b[i];
    }
    let (dx1, dg1) = rmsnorm_bwd(&dn1, &cache.x1, &p.g1, &cache.r1, l, d);
    g.g1 = dg1;

    let mut dh = dx1.clone();
    linear_dw(&cache.a, &dx1, l, d, d, &mut g.wo);
    let da = linear_dx(&dx1, l, d, &p.wo, d);

    let scale = 1.0 / (d as f32).sqrt();
    let mut dv = vec![0.0f32; l * d];
    let mut dp = vec![0.0f32; l * l];
    for i in 0..l {
        for j in 0..=i {
            let pij = cache.pmat[i * l + j];
            if pij == 0.0 {
                continue;
            }
            let mut acc = 0.0f32;
            for t in 0..d {
                acc += da[i * d + t] * cache.v[j * d + t];
            }
            dp[i * l + j] = acc;
            for t in 0..d {
                dv[j * d + t] += pij * da[i * d + t];
            }
        }
    }
    let mut ds = vec![0.0f32; l * l];
    for i in 0..l {
        let mut dot = 0.0f32;
        for j in 0..=i {
            dot += cache.pmat[i * l + j] * dp[i * l + j];
        }
        for j in 0..=i {
            ds[i * l + j] = cache.pmat[i * l + j] * (dp[i * l + j] - dot);
        }
    }
    let mut dq = vec![0.0f32; l * d];
    let mut dk = vec![0.0f32; l * d];
    for i in 0..l {
        for j in 0..=i {
            let gg = ds[i * l + j] * scale;
            if gg == 0.0 {
                continue;
            }
            for t in 0..d {
                dq[i * d + t] += gg * cache.k[j * d + t];
                dk[j * d + t] += gg * cache.q[i * d + t];
            }
        }
    }
    linear_dw(&cache.h, &dq, l, d, d, &mut g.wq);
    linear_dw(&cache.h, &dk, l, d, d, &mut g.wk);
    linear_dw(&cache.h, &dv, l, d, d, &mut g.wv);
    if std::env::var("BRN_DBG").is_ok() {
        let nrm = |x: &[f32]| (x.iter().map(|z| z * z).sum::<f32>()).sqrt();
        println!(
            "dbg: |q|={:.4} |k|={:.4} |v|={:.4} |a|={:.4} |da|={:.4} |dp|={:.3e} |ds|={:.3e} |dq|={:.3e} |dk|={:.3e} |dv|={:.3e} |dx1|={:.4}",
            nrm(&cache.q), nrm(&cache.k), nrm(&cache.v), nrm(&cache.a), nrm(&da), nrm(&dp), nrm(&ds), nrm(&dq), nrm(&dk), nrm(&dv), nrm(&dx1)
        );
    }
    let dhq = linear_dx(&dq, l, d, &p.wq, d);
    let dhk = linear_dx(&dk, l, d, &p.wk, d);
    let dhv = linear_dx(&dv, l, d, &p.wv, d);
    for i in 0..l * d {
        dh[i] += dhq[i] + dhk[i] + dhv[i];
    }
    for i in 0..l {
        for t in 0..d {
            g.emb[cache.x[i] * d + t] += dh[i * d + t];
            g.pos[i * d + t] += dh[i * d + t];
        }
    }
    g
}

fn adam(p: &mut P, g: &P, m: &mut P, v: &mut P, lr: f32, t: f32) {
    let (b1, b2, eps) = (0.9f32, 0.999f32, 1e-8f32);
    let c1 = 1.0 - b1.powf(t);
    let c2 = 1.0 - b2.powf(t);
    let mut one = |pp: &mut Vec<f32>, gg: &Vec<f32>, mm: &mut Vec<f32>, vv: &mut Vec<f32>| {
        for i in 0..pp.len() {
            let gi = gg[i];
            mm[i] = b1 * mm[i] + (1.0 - b1) * gi;
            vv[i] = b2 * vv[i] + (1.0 - b2) * gi * gi;
            pp[i] -= lr * (mm[i] / c1) / ((vv[i] / c2).sqrt() + eps);
        }
    };
    one(&mut p.emb, &g.emb, &mut m.emb, &mut v.emb);
    one(&mut p.pos, &g.pos, &mut m.pos, &mut v.pos);
    one(&mut p.wq, &g.wq, &mut m.wq, &mut v.wq);
    one(&mut p.wk, &g.wk, &mut m.wk, &mut v.wk);
    one(&mut p.wv, &g.wv, &mut m.wv, &mut v.wv);
    one(&mut p.wo, &g.wo, &mut m.wo, &mut v.wo);
    one(&mut p.w1, &g.w1, &mut m.w1, &mut v.w1);
    one(&mut p.w2, &g.w2, &mut m.w2, &mut v.w2);
    one(&mut p.g1, &g.g1, &mut m.g1, &mut v.g1);
    one(&mut p.g2, &g.g2, &mut m.g2, &mut v.g2);
}

struct Vocab {
    chars: Vec<char>,
    map: Vec<i32>,
}

impl Vocab {
    fn from_text(t: &str) -> Self {
        let mut seen = vec![false; 0x110000.min(0x2100)];
        for ch in t.chars() {
            let c = ch as u32;
            if c < 0x2100 {
                seen[c as usize] = true;
            }
        }
        let mut chars = Vec::new();
        for c in 0..seen.len() {
            if seen[c] {
                chars.push(char::from_u32(c as u32).unwrap_or('?'));
            }
        }
        let mut map = vec![-1i32; 0x2100];
        for (i, ch) in chars.iter().enumerate() {
            map[*ch as u32 as usize] = i as i32;
        }
        Vocab { chars, map }
    }
    fn id(&self, ch: char) -> usize {
        let c = ch as u32;
        if c < 0x2100 {
            let i = self.map[c as usize];
            if i >= 0 {
                return i as usize;
            }
        }
        0
    }
}

fn sample_window(
    r: &mut Rng,
    ids: &[usize],
    l: usize,
    split: usize,
) -> (Vec<usize>, Vec<usize>) {
    let start = if split == 0 {
        r.range(ids.len() - l - 1)
    } else {
        split + r.range(ids.len() - split - l - 1)
    };
    let x: Vec<usize> = ids[start..start + l].to_vec();
    let y: Vec<usize> = ids[start + 1..start + l + 1].to_vec();
    (x, y)
}

fn eval_loss(c: &Cfg, p: &P, ids: &[usize], split: usize, n: usize, r: &mut Rng) -> f32 {
    let mut tot = 0.0f32;
    for _ in 0..n {
        let (x, y) = sample_window(r, ids, c.l, split);
        tot += forward(c, p, &x, &y).loss;
    }
    tot / n as f32
}

fn gradcheck() {
    let c = Cfg {
        v: 14,
        d: 8,
        l: 7,
        hd: 16,
    };
    let mut r = Rng::new(12345);
    let mut p = P::init(&c, &mut r);
    if let Ok(z) = std::env::var("BRN_ZERO") {
        for nm in z.split(',') {
            p.zero(nm.trim());
            println!("  (nolga qo'yildi: {})", nm.trim());
        }
    }
    let names = ["emb", "pos", "wq", "wk", "wv", "wo", "w1", "w2", "g1", "g2"];
    let mut offs = vec![0usize];
    {
        let mut acc = 0usize;
        for w in [
            &p.emb, &p.pos, &p.wq, &p.wk, &p.wv, &p.wo, &p.w1, &p.w2, &p.g1, &p.g2,
        ] {
            acc += w.len();
            offs.push(acc);
        }
    }
    let x: Vec<usize> = (0..c.l).map(|_| r.range(c.v)).collect();
    let y: Vec<usize> = (0..c.l).map(|_| r.range(c.v)).collect();
    let cache = forward(&c, &p, &x, &y);
    let g = backward(&c, &p, &cache, &y);
    let base = p.flat();
    let ga = g.flat();
    let eps = 2e-3f32;
    let mut num = vec![0.0f32; base.len()];
    for idx in 0..base.len() {
        let mut b = base.clone();
        b[idx] = base[idx] + eps;
        let mut pp = p.clone();
        pp.set_flat(&b);
        let lp = forward(&c, &pp, &x, &y).loss;
        b[idx] = base[idx] - eps;
        pp.set_flat(&b);
        let lm = forward(&c, &pp, &x, &y).loss;
        num[idx] = (lp - lm) / (2.0 * eps);
    }
    let mut ok = true;
    println!("gradcheck (to'liq: {} parametr, loss={:.4})", base.len(), cache.loss);
    for k in 0..names.len() {
        let (a, b) = (offs[k], offs[k + 1]);
        let mut maxrel = 0.0f32;
        let mut maxabs = 0.0f32;
        let mut norm = 0.0f32;
        let mut bad = 0usize;
        for idx in a..b {
            norm += ga[idx] * ga[idx];
            let d_ = (num[idx] - ga[idx]).abs();
            if d_ > maxabs {
                maxabs = d_;
            }
            let denom = num[idx].abs().max(ga[idx].abs());
            if denom > 1e-6 {
                let rel = d_ / denom;
                if rel > maxrel {
                    maxrel = rel;
                }
                if rel > 0.05 && d_ > 6e-4 {
                    bad += 1;
                }
            }
        }
        norm = norm.sqrt();
        if bad > 0 {
            ok = false;
        }
        println!(
            "  {:<4} n={:<4} |g|={:.4}  max|Δ|={:.6}  max rel={:.3}  shubhali={}",
            names[k],
            b - a,
            norm,
            maxabs,
            maxrel,
            bad
        );
    }
    println!(
        "{}",
        if ok {
            "GRADIENT TO'G'RI (hammasi sonli tekshiruv bilan mos)"
        } else {
            "GRADIENT XATO — shubhali parametrlar bor"
        }
    );
}


fn apos_norm(q: &str) -> String {
    q.chars()
        .map(|c| match c {
            '\u{02BB}' | '\u{02BC}' | '\u{2019}' | '\u{2018}' | '`' | '\u{00B4}' => '\'',
            x => x,
        })
        .collect()
}

fn augment(pairs: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::with_capacity(pairs.len() * 3);
    for (q, a) in pairs {
        out.push((q.clone(), a.clone()));
        let ap = apos_norm(q);
        if ap != *q {
            out.push((ap.clone(), a.clone()));
        }
        let nop: String = q.chars().filter(|c| !matches!(c, '\'' | '\u{02BB}' | '\u{02BC}' | '\u{2019}')).collect();
        if nop != *q && nop != ap {
            out.push((nop, a.clone()));
        }
        let t: String = q
            .trim()
            .trim_end_matches(|c: char| c.is_ascii_punctuation() || c == '’' || c == '‘' || c == 'ʻ')
            .trim()
            .to_string();
        if !t.is_empty() && t != q.trim() {
            out.push((t, a.clone()));
        }
    }
    out
}

fn dedupe(pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut seen: Vec<(String, String)> = Vec::new();
    for (q, a) in pairs.into_iter().rev() {
        let k = q.trim().to_lowercase();
        if seen.iter().any(|(qq, _)| qq.trim().to_lowercase() == k) {
            continue;
        }
        seen.push((q, a));
    }
    seen.reverse();
    seen
}

fn read_done() -> usize {
    if let Ok(t) = fs::read_to_string("ai_brain/trained.json") {
        if let Some(i) = t.find("\"done\"") {
            let rest = &t[i + 6..];
            let mut s = String::new();
            let mut started = false;
            for ch in rest.chars() {
                if ch.is_ascii_digit() {
                    s.push(ch);
                    started = true;
                } else if started {
                    break;
                }
            }
            return s.parse().unwrap_or(0);
        }
    }
    0
}

fn read_pairs(path: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(t) = fs::read_to_string(path) {
        for ln in t.lines() {
            let ln = ln.trim();
            if ln.is_empty() {
                continue;
            }
            if let Ok(v) = serde_less_parse(ln) {
                out.push(v);
            }
        }
    }
    out
}

fn serde_less_parse(ln: &str) -> Result<(String, String), ()> {
    let get = |key: &str| -> Option<String> {
        let k = format!("\"{}\"", key);
        let i = ln.find(&k)? + k.len();
        let rest = &ln[i..];
        let c = rest.find(':')? + 1;
        let rest = &rest[c..];
        let q0 = rest.find('"')? + 1;
        let rest = &rest[q0..];
        let mut out = String::new();
        let mut esc = false;
        for ch in rest.chars() {
            if esc {
                out.push(match ch {
                    'n' => '\n',
                    't' => ' ',
                    other => other,
                });
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                break;
            } else {
                out.push(ch);
            }
        }
        Some(out)
    };
    let s = get("savol").ok_or(())?;
    let j = get("javob").ok_or(())?;
    Ok((s, j))
}

fn enc_pair(vb: &Vocab, q: &str, a: &str, l: usize) -> (Vec<usize>, Vec<usize>) {
    let prompt = format!("### Savol:\n{}\n\n### Javob:\n", q.trim());
    let mut ids: Vec<usize> = prompt.chars().map(|ch| vb.id(ch)).collect();
    let plen = ids.len();
    for ch in a.trim().chars().chain(std::iter::once('\n')) {
        ids.push(vb.id(ch));
    }
    if ids.len() > l {
        ids.truncate(l);
    }
    let n = ids.len();
    if n < 2 {
        return (vec![0usize], vec![IGN]);
    }
    let x: Vec<usize> = ids[..n - 1].to_vec();
    let mut y = vec![IGN; n - 1];
    for i in 0..n - 1 {
        if i + 1 >= plen {
            y[i] = ids[i + 1];
        }
    }
    (x, y)
}

fn ask(c: &Cfg, p: &P, vb: &Vocab, q: &str, n: usize) -> (String, f32) {
    let prompt = format!("### Savol:\n{}\n\n### Javob:\n", q.trim());
    let mut ids: Vec<usize> = prompt.chars().map(|ch| vb.id(ch)).collect();
    let mut r = Rng::new(4242);
    let mut out = String::new();
    let mut lp = 0.0f32;
    let mut cnt = 0.0f32;
    let mut seen: std::collections::HashMap<u64, u8> = std::collections::HashMap::new();
    for _ in 0..n {
        let start = ids.len().saturating_sub(c.l);
        let ctx: Vec<usize> = ids[start..].to_vec();
        let y = ctx.clone();
        let cache = forward(c, p, &ctx, &y);
        let row = (ctx.len() - 1) * c.v;
        let mut acc = r.f() * 0.0;
        let tail: Vec<usize> = ids.iter().rev().take(2).cloned().collect();
        let mut pick = 0usize;
        let mut best = f32::NEG_INFINITY;
        let mut alt = 0usize;
        let mut alt_p = f32::NEG_INFINITY;
        for j in 0..c.v {
            let pr = cache.probs[row + j];
            acc += pr;
            let banned = if tail.len() == 2 {
                let key = (tail[1] as u64) << 40 | (tail[0] as u64) << 20 | j as u64;
                *seen.get(&key).unwrap_or(&0) >= 2
            } else {
                false
            };
            if banned {
                if pr > alt_p {
                    alt_p = pr;
                    alt = j;
                }
                continue;
            }
            if pr > best {
                best = pr;
                pick = j;
            }
        }
        let _ = acc;
        if best == f32::NEG_INFINITY {
            pick = alt;
        }
        if tail.len() == 2 {
            let key = (tail[1] as u64) << 40 | (tail[0] as u64) << 20 | pick as u64;
            *seen.entry(key).or_insert(0) += 1;
        }
        ids.push(pick);
        let ch = vb.chars[pick];
        if ch == '\n' {
            break;
        }
        out.push(ch);
        lp += best.max(1e-9).ln();
        cnt += 1.0;
    }
    let conf = if cnt > 0.0 { (lp / cnt).exp() } else { 0.0 };
    (out, conf)
}

fn ask_best(c: &Cfg, p: &P, vb: &Vocab, q: &str, n: usize) -> (String, f32) {
    let (mut best, mut bc) = ask(c, p, vb, q, n);
    let stripped: String = q
        .trim()
        .trim_end_matches(|ch: char| ch.is_ascii_punctuation() || ch == '’' || ch == '‘' || ch == 'ʻ')
        .trim()
        .to_string();
    if !stripped.is_empty() && stripped != q.trim() {
        let (t2, c2) = ask(c, p, vb, &stripped, n);
        if c2 > bc {
            best = t2;
            bc = c2;
        }
    }
    (best, bc)
}

fn save(path: &str, c: &Cfg, p: &P, vb: &Vocab) {
    let mut buf: Vec<u8> = Vec::new();
    buf.extend_from_slice(b"BRN1");
    for n in [c.v, c.d, c.l, c.hd, vb.chars.len()] {
        buf.extend_from_slice(&(n as u32).to_le_bytes());
    }
    for ch in &vb.chars {
        buf.extend_from_slice(&(*ch as u32).to_le_bytes());
    }
    for w in p.flat() {
        buf.extend_from_slice(&w.to_le_bytes());
    }
    fs::write(path, buf).unwrap();
    println!("saqlandi: {} ({} KB)", path, fs::metadata(path).unwrap().len() / 1024);
}

fn load(path: &str) -> (Cfg, P, Vocab) {
    let b = fs::read(path).unwrap();
    assert_eq!(&b[0..4], b"BRN1");
    let rd = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize;
    let c = Cfg {
        v: rd(4),
        d: rd(8),
        l: rd(12),
        hd: rd(16),
    };
    let nch = rd(20);
    let mut off = 24;
    let mut chars = Vec::new();
    for _ in 0..nch {
        let cp = rd(off);
        off += 4;
        chars.push(char::from_u32(cp as u32).unwrap_or('?'));
    }
    let mut map = vec![-1i32; 0x2100];
    for (i, ch) in chars.iter().enumerate() {
        let cu = *ch as u32;
        if cu < 0x2100 {
            map[cu as usize] = i as i32;
        }
    }
    let mut p = P::zeros(&c);
    let n = p.len();
    let mut data = vec![0.0f32; n];
    for i in 0..n {
        data[i] = f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]);
        off += 4;
    }
    p.set_flat(&data);
    (c, p, Vocab { chars, map })
}

fn generate(c: &Cfg, p: &P, vb: &Vocab, prompt: &str, n: usize, temp: f32) -> String {
    let mut ids: Vec<usize> = prompt.chars().map(|ch| vb.id(ch)).collect();
    if ids.is_empty() {
        ids.push(0);
    }
    let mut r = Rng::new(99);
    let mut out = String::new();
    let seed: Vec<usize> = ids.clone();
    let mut k = 0usize;
    while ids.len() < c.l + 1 {
        ids.push(seed[k % seed.len()]);
        k += 1;
    }
    for _ in 0..n {
        let l = ids.len();
        if l >= c.l + 1 {
            let start = l - c.l;
            let ctx: Vec<usize> = ids[start..l].to_vec();
            let y = ctx.clone();
            let cache = forward(c, p, &ctx, &y);
            let row = (c.l - 1) * c.v;
            let mut probs: Vec<f32> = cache.probs[row..row + c.v].to_vec();
            if temp > 0.0 {
                let mut sum = 0.0f32;
                for z in probs.iter_mut() {
                    *z = (*z).max(1e-9).powf(1.0 / temp);
                    sum += *z;
                }
                for z in probs.iter_mut() {
                    *z /= sum;
                }
            }
            let mut acc = r.f();
            let mut pick = 0usize;
            for (i, pr) in probs.iter().enumerate() {
                acc -= *pr;
                if acc <= 0.0 {
                    pick = i;
                    break;
                }
                pick = i;
            }
            ids.push(pick);
            out.push(vb.chars[pick]);
        } else {
            ids.push(0);
        }
    }
    out
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cmd = a.get(1).map(|s| s.as_str()).unwrap_or("train");
    match cmd {
        "gradcheck" => gradcheck(),
        "train" => {
            let steps: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(800);
            let d: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(64);
            let l: usize = a.get(4).and_then(|s| s.parse().ok()).unwrap_or(64);
            let text = fs::read_to_string("brain/data/uz.txt").expect("brain/data/uz.txt yo'q");
            let vb = Vocab::from_text(&text);
            let ids: Vec<usize> = text.chars().map(|ch| vb.id(ch)).collect();
            let split = (ids.len() as f32 * 0.95) as usize;
            let c = Cfg {
                v: vb.chars.len(),
                d,
                l,
                hd: d * 4,
            };
            let mut r = Rng::new(7);
            let mut p = P::init(&c, &mut r);
            let mut m = P::zeros(&c);
            let mut vv = P::zeros(&c);
            println!(
                "matn: {} belgi, lug'at: {}, model: {} parametr (d={}, qatlam=1, ctx={})",
                ids.len(),
                c.v,
                p.len(),
                d,
                l
            );
            let t0 = Instant::now();
            let mut tok = 0usize;
            for step in 1..=steps {
                let (x, y) = sample_window(&mut r, &ids, l, 0);
                let cache = forward(&c, &p, &x, &y);
                let g = backward(&c, &p, &cache, &y);
                let lr = 3e-3f32 * (0.5 + 0.5 * (1.0 - step as f32 / steps as f32));
                adam(&mut p, &g, &mut m, &mut vv, lr, step as f32);
                tok += l;
                if step % 25 == 0 || step == 1 {
                    let sec = t0.elapsed().as_secs_f64().max(1e-9);
                    println!(
                        "step {}/{}: loss={:.4} | {:.0} tok/s | {:.1} ms/step | {:.1} daq",
                        step,
                        steps,
                        cache.loss,
                        tok as f64 / sec,
                        sec * 1000.0 / step as f64,
                        sec / 60.0
                    );
                }
            }
            let vl = eval_loss(&c, &p, &ids, split, 10, &mut r);
            let tl = eval_loss(&c, &p, &ids, 0, 10, &mut r);
            println!("\ntrain loss={:.4}, val loss={:.4}", tl, vl);
            println!(
                "jami: {:.1} s, {:.0} tok/s",
                t0.elapsed().as_secs_f64(),
                tok as f64 / t0.elapsed().as_secs_f64()
            );
            save("brain/brain.bin", &c, &p, &vb);
            for prompt in ["Salom", "Anime", "Foydalanuvchi"] {
                let g = generate(&c, &p, &vb, prompt, 120, 0.8);
                println!("\n>> {} ...\n{}", prompt, g.replace('\n', " "));
            }
        }
        "trainpairs" => {
            let steps: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(600);
            let raw = read_pairs("ai_brain/pairs.jsonl");
            let mut done = read_done();
            if done > raw.len() {
                done = 0;
            }
            let fresh: Vec<(String, String)> = if done < raw.len() {
                dedupe(augment(&raw[done..]))
            } else {
                Vec::new()
            };
            let pairs = dedupe(augment(&raw));
            let raw_total = raw.len();
            if fresh.is_empty() && std::path::Path::new("ai_brain/brain.bin").exists() {
                println!(
                    "yangi juftlik yo'q (jami {}, o'qilgan {}) — o'qitish shart emas",
                    raw_total,
                    done
                );
                return;
            }
            let text = fs::read_to_string("brain/data/uz.txt").unwrap_or_default();
            let (c, mut p, vb) = if std::path::Path::new("ai_brain/brain.bin").exists() {
                load("ai_brain/brain.bin")
            } else {
                let vb = Vocab::from_text(if text.is_empty() { "salom" } else { &text });
                let c = Cfg {
                    v: vb.chars.len(),
                    d: 160,
                    l: 192,
                    hd: 640,
                };
                let mut r = Rng::new(11);
                let pp = P::init(&c, &mut r);
                (c, pp, vb)
            };
            let ids: Vec<usize> = text.chars().map(|ch| vb.id(ch)).collect();
            let split = (ids.len() as f32 * 0.95) as usize;
            let mut m = P::zeros(&c);
            let mut vv = P::zeros(&c);
            let long = fresh
                .iter()
                .filter(|(q, a)| q.chars().count() + a.chars().count() + 24 > c.l)
                .count();
            if long > 0 {
                println!(
                    "ogohlantirish: {} juftlik kontekstdan uzun ({} belgi), kesiladi",
                    long, c.l
                );
            }
            let mut r = Rng::new(31);
            println!(
                "miyya: {} parametr, xotirada {} juftlik, yangi {}, qadam {}",
                p.len(),
                raw_total,
                fresh.len(),
                steps
            );
            let t0 = Instant::now();
            let mut tok = 0usize;
            for step in 1..=steps {
                let pick = step % 10;
                let (x, y) = if pick < 5 {
                    let (q, an) = &fresh[step % fresh.len().max(1)];
                    enc_pair(&vb, q, an, c.l)
                } else if pick < 8 && !pairs.is_empty() {
                    let (q, an) = &pairs[r.range(pairs.len())];
                    enc_pair(&vb, q, an, c.l)
                } else if ids.len() > c.l + 2 {
                    sample_window(&mut r, &ids, c.l, 0)
                } else {
                    let (q, an) = &fresh[step % fresh.len().max(1)];
                    enc_pair(&vb, q, an, c.l)
                };
                let cache = forward(&c, &p, &x, &y);
                let g = backward(&c, &p, &cache, &y);
                let lr = 2e-3f32 * (0.4 + 0.6 * (1.0 - step as f32 / steps as f32));
                adam(&mut p, &g, &mut m, &mut vv, lr, step as f32);
                tok += x.len();
            }
            let sec = t0.elapsed().as_secs_f64();
            println!(
                "o'qitildi: {:.1} s, {:.0} tok/s, {:.1} ms/qadam",
                sec,
                tok as f64 / sec,
                sec * 1000.0 / steps as f64
            );
            save("ai_brain/brain.bin", &c, &p, &vb);
            let mark = format!(
                "{{\"done\": {}, \"steps\": {}, \"at\": {}}}",
                raw_total,
                steps,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            );
            fs::write("ai_brain/trained.json", mark).unwrap();
            if !fresh.is_empty() {
                for (q, an) in fresh.iter().take(2) {
                    println!(
                        "\n>> {}\n   kutildi: {}\n   javob:   {}",
                        q,
                        an,
                        ask_best(&c, &p, &vb, q, 80).0
                    );
                }
            }
            println!("(val loss {:.3})", eval_loss(&c, &p, &ids, split, 4, &mut r));
        }
        "ask" => {
            if !std::path::Path::new("ai_brain/brain.bin").exists() {
                println!("miyya hali o'qitilmagan");
                return;
            }
            let (c, p, vb) = load("ai_brain/brain.bin");
            let q = a[2..].join(" ");
            let n: usize = 160;
            let (t, cf) = ask_best(&c, &p, &vb, &q, n);
            println!("{}\n@@conf={:.3}", t, cf);
        }
        "gen" => {
            let (c, p, vb) = load("brain/brain.bin");
            let prompt = a.get(2).cloned().unwrap_or_else(|| "Salom".to_string());
            let n: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(200);
            println!("{}", generate(&c, &p, &vb, &prompt, n, 0.8));
        }
        "bench" => {
            let (c, p, vb) = load("brain/brain.bin");
            let t0 = Instant::now();
            let out = generate(&c, &p, &vb, "Salom", 100, 0.0);
            let sec = t0.elapsed().as_secs_f64();
            println!(
                "inference: 100 belgi {:.2} s, {:.0} belgi/s, model {} parametr",
                sec,
                100.0 / sec,
                p.len()
            );
            println!("{}", out);
        }
        _ => println!("buyruqlar: gradcheck | train [steps] [d] [len] | gen <prompt> <n> | bench"),
    }
}
