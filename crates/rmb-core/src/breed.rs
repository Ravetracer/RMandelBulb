// SPDX-License-Identifier: LGPL-2.1-or-later

//! Breeding for the explore lane: a child scene from two parents (`cross`), picked out of a
//! list at random (`breed`) or in turn for a whole generation (`generation_pairs`).
//!
//! The child takes its shape (formulas, camera, ray marching, composition) from one parent,
//! the "shape parent", so the camera fits the fractal. Its formulas are the shape parent's,
//! blended with the other parent's parameters when both use the same formulas, or, now and
//! then, a hybrid with the other parent's main formula appended (kept only when it still
//! frames). The other setting groups (colors, lighting, atmosphere, post effects) each come
//! from one parent or a blend of both; a child is never a copy of its shape parent. A little
//! mutation (`explore::mutate`) follows.
//! The same parents and seed always give the same child.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::explore::{Mutation, Rand, coverage, mutate};
use crate::scene::{Fractal, Scene};

/// Share of the view the fractal must fill for a hybrid child to stay.
const HYBRID_COVERAGE: std::ops::RangeInclusive<f64> = 0.2..=0.97;

/// How a setting group of the child comes about.
#[derive(Clone, Copy, Debug)]
enum Pick {
    /// From the first parent.
    A,
    /// From the second parent.
    B,
    /// Blended: 0 is the first parent, 1 the second.
    Blend(f64),
}

impl Pick {
    fn random(rnd: &mut Rand) -> Pick {
        let u = rnd.unit();
        if u < 0.3 {
            Pick::Blend(rnd.range(0.25, 0.75))
        } else if u < 0.65 {
            Pick::A
        } else {
            Pick::B
        }
    }

    fn apply<T: Serialize + DeserializeOwned + Clone>(self, a: &T, b: &T) -> T {
        match self {
            Pick::A => a.clone(),
            Pick::B => b.clone(),
            Pick::Blend(t) => blend(a, b, t),
        }
    }
}

/// Blends two values of the same type field by field (`blend_value`); falls back to the
/// nearer one when the blend does not read back.
pub fn blend<T: Serialize + DeserializeOwned + Clone>(a: &T, b: &T, t: f64) -> T {
    let near = if t < 0.5 { a } else { b };
    match (serde_json::to_value(a), serde_json::to_value(b)) {
        (Ok(va), Ok(vb)) => serde_json::from_value(blend_value(&va, &vb, t)).unwrap_or_else(|_| near.clone()),
        _ => near.clone(),
    }
}

/// Blends two JSON values (`t` 0 gives `a`, 1 gives `b`): numbers are interpolated (whole
/// numbers stay whole), objects and lists of the same length are blended per entry, all
/// else (text, switches, lists of other lengths, different kinds) comes from the nearer one.
pub fn blend_value(a: &Value, b: &Value, t: f64) -> Value {
    let near = || if t < 0.5 { a.clone() } else { b.clone() };
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (Some(fx), Some(fy)) = (x.as_f64(), y.as_f64()) else { return near() };
            let v = fx + (fy - fx) * t;
            if x.is_f64() || y.is_f64() {
                serde_json::Number::from_f64(v).map_or_else(near, Value::Number)
            } else if x.is_u64() && y.is_u64() {
                Value::from(v.round() as u64)
            } else {
                Value::from(v.round() as i64)
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            // Enums with data are objects keyed by the variant: other variants take the nearer one.
            if x.len() != y.len() || x.keys().any(|k| !y.contains_key(k)) {
                return near();
            }
            Value::Object(x.iter().map(|(k, v)| (k.clone(), blend_value(v, &y[k], t))).collect())
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => Value::Array(x.iter().zip(y).map(|(v, w)| blend_value(v, w, t)).collect()),
        _ => near(),
    }
}

/// The formula names of a fractal, in order.
fn formula_names(f: &Fractal) -> Vec<&str> {
    f.slots.iter().map(|s| s.formula.as_str()).collect()
}

/// Blends two fractals with the same formulas (`t` 0 gives `a`). Whole-number, choice and
/// switch parameters keep `a`'s values, so the formulas run as in `a`.
fn blend_fractal(a: &Fractal, b: &Fractal, t: f64) -> Fractal {
    let mut f = blend(a, b, t);
    for (slot, orig) in f.slots.iter_mut().zip(&a.slots) {
        let Some(def) = crate::formula::find(&slot.formula) else { continue };
        for p in &def.def.params {
            if matches!(p.kind, crate::formula::ParamKind::Bool | crate::formula::ParamKind::Int | crate::formula::ParamKind::Enum) {
                match orig.params.get(&p.ident) {
                    Some(v) => slot.params.insert(p.ident.clone(), *v),
                    None => slot.params.remove(&p.ident),
                };
            }
        }
    }
    f.max_iterations = a.max_iterations;
    f.min_iterations = a.min_iterations;
    f
}

/// A hybrid: `a`'s formulas with `b`'s main formula (the first one that is not a transform)
/// appended. None when it does not fit (too many slots, combined or interpolated chains, no
/// main formula in `b`, or `b`'s formula is already there).
fn hybrid(a: &Fractal, b: &Fractal) -> Option<Fractal> {
    if a.slots.len() >= crate::scene::MAX_SLOTS || a.combine.is_some() || a.blend.is_some() || b.combine.is_some() {
        return None;
    }
    let main = b.slots.iter().find(|s| s.iterations > 0 && crate::formula::find(&s.formula).is_some_and(|f| !f.def.transform))?;
    if a.slots.iter().any(|s| s.formula == main.formula) {
        return None;
    }
    let mut f = a.clone();
    f.slots.push(main.clone());
    Some(f)
}

/// Picks two different parents (indices) out of `n` ≥ 2; the first is the shape parent.
fn two_of(n: usize, rnd: &mut Rand) -> (usize, usize) {
    let i = ((rnd.unit() * n as f64) as usize).min(n - 1);
    let mut j = ((rnd.unit() * (n - 1) as f64) as usize).min(n - 2);
    if j >= i {
        j += 1;
    }
    (i, j)
}

/// The parent pairs (shape parent, other parent) of a generation of `count` children out of
/// `n` ≥ 2 parents: every ordered pair in turn, so each parent is the shape parent as often
/// as the others, in an order from `seed`.
pub fn generation_pairs(n: usize, count: usize, seed: u64) -> Vec<(usize, usize)> {
    let all: Vec<(usize, usize)> = (0..n).flat_map(|i| (0..n).filter(move |&j| j != i).map(move |j| (i, j))).collect();
    if all.is_empty() {
        return Vec::new();
    }
    let mut rnd = Rand::new(seed);
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let mut round = all.clone();
        for k in (1..round.len()).rev() {
            let r = ((rnd.unit() * (k + 1) as f64) as usize).min(k);
            round.swap(k, r);
        }
        out.extend(round.into_iter().take(count - out.len()));
    }
    out
}

/// A child of `parents` (two are picked at random when there are more; see `cross`). One
/// parent gives a mutation of it, none the default scene.
pub fn breed(parents: &[Scene], mutation: f64, seed: u64) -> Scene {
    match parents.len() {
        0 => Scene::default(),
        1 => mutate(&parents[0], Mutation::All, mutation.clamp(0.3, 1.0), seed),
        n => {
            let mut rnd = Rand::new(seed);
            let (i, j) = two_of(n, &mut rnd);
            cross(&parents[i], &parents[j], mutation, rnd.seed())
        }
    }
}

/// A child of the shape parent `p` and the other parent `q`. `mutation` (0..1) is the chance
/// and strength of a mutation on top.
pub fn cross(p: &Scene, q: &Scene, mutation: f64, seed: u64) -> Scene {
    let mutation = mutation.clamp(0.0, 1.0);
    let mut rnd = Rand::new(seed);
    // Shape: everything that belongs to the camera and the fractal comes from p.
    let mut s = p.clone();
    if formula_names(&p.fractal) == formula_names(&q.fractal) {
        // p stays the larger share, so its camera still fits.
        if rnd.chance(0.7) {
            s.fractal = blend_fractal(&p.fractal, &q.fractal, rnd.range(0.15, 0.5));
        }
    } else if rnd.chance(0.35)
        && let Some(f) = hybrid(&p.fractal, &q.fractal)
    {
        s.fractal = f;
        if !HYBRID_COVERAGE.contains(&coverage(&s, 5)) {
            s.fractal = p.fractal.clone();
        }
    }
    s.material = Pick::random(&mut rnd).apply(&p.material, &q.material);
    let light = Pick::random(&mut rnd);
    s.lighting = light.apply(&p.lighting, &q.lighting);
    s.windows = light.apply(&p.windows, &q.windows);
    let air = Pick::random(&mut rnd);
    s.background = air.apply(&p.background, &q.background);
    s.sky = air.apply(&p.sky, &q.sky);
    s.fog = air.apply(&p.fog, &q.fog);
    s.post = Pick::random(&mut rnd).apply(&p.post, &q.post);
    for (name, src) in &q.formulas {
        s.formulas.entry(name.clone()).or_insert_with(|| src.clone());
    }
    // Never a copy of the shape parent: the first group that differs comes from the other
    // parent, and when the parents differ only in shape, the child mutates.
    let copy = |s: &Scene| s.fractal == p.fractal && s.material == p.material && s.lighting == p.lighting && s.windows == p.windows && s.background == p.background && s.sky == p.sky && s.fog == p.fog && s.post == p.post;
    if copy(&s) {
        if p.material != q.material {
            s.material = q.material.clone();
        } else if p.lighting != q.lighting || p.windows != q.windows {
            s.lighting = q.lighting.clone();
            s.windows = q.windows.clone();
        } else if p.background != q.background || p.sky != q.sky || p.fog != q.fog {
            s.background = q.background.clone();
            s.sky = q.sky.clone();
            s.fog = q.fog.clone();
        } else {
            s.post = q.post.clone();
        }
    }
    let force = copy(&s);
    let seed = rnd.seed();
    if force || (mutation > 0.0 && rnd.chance(mutation)) {
        s = mutate(&s, Mutation::All, mutation.max(0.3), seed);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explore::{RandomKind, random_framed};

    fn parents() -> Vec<Scene> {
        vec![random_framed(RandomKind::Bulbs, 3, 4), random_framed(RandomKind::Boxes, 5, 4)]
    }

    #[test]
    fn numbers_blend_and_the_rest_comes_from_the_nearer_value() {
        let a = serde_json::json!({"x": 1.0, "n": 2, "s": "a", "on": true, "l": [1.0, 2.0], "m": [1.0], "e": {"One": 1.0}});
        let b = serde_json::json!({"x": 3.0, "n": 5, "s": "b", "on": false, "l": [3.0, 4.0], "m": [1.0, 2.0], "e": {"Two": 2.0}});
        let c = blend_value(&a, &b, 0.25);
        assert_eq!(c["x"], 1.5);
        assert_eq!(c["n"], 3);
        assert!(c["n"].is_u64());
        assert_eq!(c["s"], "a");
        assert_eq!(c["on"], true);
        assert_eq!(c["l"], serde_json::json!([1.5, 2.5]));
        assert_eq!(c["m"], serde_json::json!([1.0]));
        assert_eq!(c["e"], serde_json::json!({"One": 1.0}));
        assert_eq!(blend_value(&a, &b, 0.75)["s"], "b");
    }

    #[test]
    fn children_are_repeatable_and_mix_their_parents() {
        let ps = parents();
        assert_eq!(breed(&ps, 0.2, 7), breed(&ps, 0.2, 7));
        let (mut from_a, mut from_b) = (false, false);
        for seed in 0..24 {
            let c = breed(&ps, 0.0, seed);
            let names = formula_names(&c.fractal);
            let shape = ps.iter().find(|p| names.starts_with(&formula_names(&p.fractal))).expect("formulas of a parent");
            assert_eq!(c.camera, shape.camera, "the camera goes with the shape");
            from_a |= c.material == ps[0].material && c.fractal.slots[0].formula == ps[1].fractal.slots[0].formula;
            from_b |= c.material == ps[1].material && c.fractal.slots[0].formula == ps[0].fractal.slots[0].formula;
        }
        assert!(from_a && from_b, "colors cross over to the other parent's shape");
    }

    #[test]
    fn children_never_copy_a_parent() {
        let ps = parents();
        for seed in 0..24 {
            let c = breed(&ps, 0.0, seed);
            assert!(c != ps[0] && c != ps[1], "seed {seed} copies a parent");
        }
        // Parents that differ only in shape still give new children.
        let mut b = ps[1].clone();
        b.material = ps[0].material.clone();
        b.lighting = ps[0].lighting.clone();
        b.post = ps[0].post.clone();
        let same = [ps[0].clone(), b];
        assert!((0..12).all(|seed| { let c = breed(&same, 0.0, seed); c != same[0] && c != same[1] }));
    }

    #[test]
    fn a_generation_uses_every_parent_pair() {
        let pairs = generation_pairs(4, 12, 9);
        assert_eq!(pairs.len(), 12);
        let mut seen = pairs.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 12, "all ordered pairs of four parents, once each");
        assert!(pairs.iter().all(|(i, j)| i != j && *i < 4 && *j < 4));
        let first = generation_pairs(2, 5, 1).iter().filter(|p| p.0 == 0).count();
        assert!((2..=3).contains(&first), "two parents take turns as the shape parent");
        assert!(generation_pairs(1, 3, 1).is_empty());
    }

    #[test]
    fn same_formulas_blend_their_parameters() {
        let a = random_framed(RandomKind::Bulbs, 3, 4);
        let mut b = a.clone();
        let def = crate::formula::find(&a.fractal.slots[0].formula).unwrap();
        let p = def.def.params.iter().find(|p| matches!(p.kind, crate::formula::ParamKind::Float)).expect("a float parameter");
        let va = a.fractal.slots[0].value(p);
        b.fractal.slots[0].params.insert(p.ident.clone(), va + 1.0);
        let blended = (0..16).map(|seed| breed(&[a.clone(), b.clone()], 0.0, seed).fractal.slots[0].value(p)).filter(|v| *v > va && *v < va + 1.0).count();
        assert!(blended > 0, "no child lies between its parents");
    }

    #[test]
    fn one_parent_mutates_and_none_gives_the_default() {
        let ps = parents();
        assert!((0..4).any(|seed| breed(&ps[..1], 0.5, seed) != ps[0]));
        assert_eq!(breed(&[], 0.5, 1), Scene::default());
    }
}
