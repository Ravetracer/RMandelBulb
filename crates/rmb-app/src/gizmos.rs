// SPDX-License-Identifier: LGPL-2.1-or-later

//! Light gizmos in the view: every light drawn by its type, handles on the selected one.
//!
//! - Point: a sun icon. Spot: icon, cone (to the aim point) and the aim point. Area: the
//!   rectangle with an arrow toward where it shines. Line: the tube between its ends.
//! - Directional lights are dots on a dial in the corner of the view: the dial is the view seen
//!   from the camera, a filled dot shines from the camera's side, a hollow one from behind.
//! - Handles of the selected light: position, aim point (line: other end), the spot's cone rim
//!   (angle), the area's corner (size), the dial dot (direction). Handles move in the plane
//!   facing the camera; with Shift toward or away from the camera.
//! - The selected composed object has handles by `GizmoMode`: move arrows along the world
//!   axes, rotation rings about its own axes, or scale handles along its own axes (stretch)
//!   with the center for the uniform scale.

use egui::{Color32, Painter, Pos2, Rect, Stroke, Vec2, pos2, vec2};
use rmb_core::render::ViewFrame;
use rmb_core::scene::{Camera, LightKind, Projection, Scene};
use rmb_core::{V3, v3};

use crate::theme;

/// A draggable part of a light gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Position(usize),
    Target(usize),
    Rim(usize),
    Corner(usize),
    Dial(usize),
    /// Move along world axis 0 (x), 1 (y) or 2 (z).
    Axis(usize, usize),
    /// Center and axis arrows of composed object k ([`MAIN`]: the main fractal).
    ObjCenter(usize),
    ObjAxis(usize, usize),
    /// Rotation ring of object k about its own axis.
    ObjRing(usize, usize),
    /// Stretch handle of object k along its own axis, and the uniform scale (center).
    ObjScale(usize, usize),
    ObjScaleAll(usize),
}

/// What the handles of the selected object do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GizmoMode {
    #[default]
    Move,
    Rotate,
    Scale,
}

impl GizmoMode {
    pub const ALL: [GizmoMode; 3] = [GizmoMode::Move, GizmoMode::Rotate, GizmoMode::Scale];

    pub fn label(self) -> &'static str {
        match self {
            GizmoMode::Move => "Move",
            GizmoMode::Rotate => "Rotate",
            GizmoMode::Scale => "Scale",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            GizmoMode::Move => egui_phosphor::regular::ARROWS_OUT_CARDINAL,
            GizmoMode::Rotate => egui_phosphor::regular::ARROW_CLOCKWISE,
            GizmoMode::Scale => egui_phosphor::regular::RESIZE,
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            GizmoMode::Move => "Handles of the selected object move it: arrows along the world axes, the center in the view plane (Shift: toward or away from the camera)",
            GizmoMode::Rotate => "Handles of the selected object turn it: drag a ring to turn about the object's own axis",
            GizmoMode::Scale => "Handles of the selected object resize it: drag an axis handle to stretch along the object's own axis, the center to scale it as a whole",
        }
    }
}

/// Radius of the rotation rings relative to the arrow length.
const RING: f64 = 0.85;
/// Points per rotation ring (drawing and picking).
const RING_POINTS: usize = 48;

/// World axes and their colors (x red, y green, z blue, as in 3D editors).
pub const AXES: [(V3, Color32, &str); 3] = [
    (V3 { x: 1.0, y: 0.0, z: 0.0 }, Color32::from_rgb(235, 80, 80), "X"),
    (V3 { x: 0.0, y: 1.0, z: 0.0 }, Color32::from_rgb(110, 200, 80), "Y"),
    (V3 { x: 0.0, y: 0.0, z: 1.0 }, Color32::from_rgb(80, 140, 240), "Z"),
];

/// Length of the move arrows in pixels.
const ARROW_PX: f64 = 70.0;

/// Projection of the view for one eye: camera, projection and stereo of the scene
/// (`ViewFrame::project`, the inverse of the renderers' rays) and the eye's part of the view.
/// Without stereo and for anaglyphs there is one, for the camera itself.
#[derive(Clone)]
pub struct Proj {
    cam: Camera,
    view: ViewFrame,
    /// -1 left, 1 right, 0 the camera itself.
    eye: f64,
    /// Width / height of the eye's image.
    aspect: f64,
    t: f64,
    /// The eye's part of the view.
    pub rect: Rect,
}

/// Screen distance (in eye images) above which neighbor points of a curve are not joined: the
/// seam of a panorama, the far side of a fisheye.
const JUMP: f32 = 0.35;

impl Proj {
    /// One projection per eye image of `scene` shown in `rect`.
    pub fn views(scene: &Scene, rect: Rect) -> Vec<Proj> {
        let view = ViewFrame::new(scene);
        let aspect = view.eye_aspect(scene.aspect());
        let cam = &scene.camera;
        view.eye_parts()
            .into_iter()
            .map(|(eye, [l, t, r, b])| {
                let x = |f: f64| rect.left() + rect.width() * f as f32;
                let y = |f: f64| rect.top() + rect.height() * f as f32;
                Proj { cam: cam.clone(), view, eye, aspect, t: cam.tan_half_fov(), rect: Rect::from_min_max(pos2(x(l), y(t)), pos2(x(r), y(b))) }
            })
            .collect()
    }

    /// The projection whose eye image holds `p` (the first one if none).
    pub fn at(projs: &[Proj], p: Pos2) -> Option<&Proj> {
        projs.iter().find(|q| q.rect.contains(p)).or(projs.first())
    }

    /// Straight lines stay straight (perspective, also per eye).
    fn linear(&self) -> bool {
        self.view.projection == Projection::Perspective
    }

    /// Where the eye's rays start.
    fn origin(&self) -> V3 {
        self.cam.position + self.cam.right * (self.eye * self.view.half_eye)
    }

    fn depth(&self, p: V3) -> f64 {
        (p - self.origin()).dot(self.cam.forward)
    }

    fn pos(&self, sx: f64, sy: f64) -> Pos2 {
        pos2(self.rect.center().x + sx as f32 * self.rect.width() * 0.5, self.rect.center().y - sy as f32 * self.rect.height() * 0.5)
    }

    pub fn screen(&self, p: V3) -> Option<Pos2> {
        let (sx, sy) = self.view.project(&self.cam, p, self.aspect, self.eye)?;
        (sx.abs() < 50.0 && sy.abs() < 50.0).then(|| self.pos(sx, sy))
    }

    /// Two directions across the view ray to `p` (screen right and up near the image center).
    fn across(&self, p: V3) -> (V3, V3) {
        let d = (p - self.origin()).normalize();
        let mut up = self.cam.up - d * d.dot(self.cam.up);
        if up.length() < 1e-6 {
            up = self.cam.forward - d * d.dot(self.cam.forward);
        }
        let up = up.normalize();
        (d.cross(up).normalize(), up)
    }

    /// Screen offsets (pixels) of a small move from `p` along `a` and `b` (`eps` world units).
    fn jacobian(&self, p: V3, a: V3, b: V3, eps: f64) -> Option<(Vec2, Vec2)> {
        let s0 = self.screen(p)?;
        let (sa, sb) = (self.screen(p + a * eps)? - s0, self.screen(p + b * eps)? - s0);
        let limit = self.rect.width().max(self.rect.height()) * JUMP;
        (sa.length() < limit && sb.length() < limit).then_some((sa, sb))
    }

    /// World length of one pixel at `p`.
    fn world_per_px(&self, p: V3) -> f64 {
        let flat = 2.0 * self.depth(p).max(1e-9) * self.t / self.rect.height() as f64;
        if self.linear() {
            return flat;
        }
        let dist = (p - self.origin()).length().max(1e-12);
        let eps = dist * 1e-3;
        let (_, up) = self.across(p);
        match self.screen(p).zip(self.screen(p + up * eps)) {
            Some((a, b)) if (b - a).length() > 1e-6 && (b - a).length() < self.rect.height() * JUMP => eps / (b - a).length() as f64,
            _ => 2.0 * dist * self.t / self.rect.height() as f64,
        }
    }

    /// A world segment on screen as runs of points: straight in the perspective (clipped where
    /// it passes behind the eye), else sampled densely enough for the curve, broken where it
    /// leaves the projection or jumps (a panorama's seam).
    pub fn runs(&self, a: V3, b: V3) -> Vec<Vec<Pos2>> {
        if self.linear() {
            let near = 1e-4 * (self.cam.position.length() + 1.0);
            let (za, zb) = (self.depth(a), self.depth(b));
            if za < near && zb < near {
                return Vec::new();
            }
            let (a, b) = if za < near {
                (a + (b - a) * ((near - za) / (zb - za)), b)
            } else if zb < near {
                (a, a + (b - a) * ((near - za) / (zb - za)))
            } else {
                (a, b)
            };
            return match (self.view.project(&self.cam, a, self.aspect, self.eye), self.view.project(&self.cam, b, self.aspect, self.eye)) {
                (Some(p), Some(q)) => vec![vec![self.pos(p.0, p.1), self.pos(q.0, q.1)]],
                _ => Vec::new(),
            };
        }
        let o = self.origin();
        let angle = (a - o).normalize().dot((b - o).normalize()).clamp(-1.0, 1.0).acos();
        let span = match self.view.projection {
            Projection::Fisheye | Projection::FisheyeCircle => self.view.fisheye_half,
            _ => std::f64::consts::FRAC_PI_2,
        };
        let n = ((angle / (span / 48.0)).ceil() as usize).clamp(1, 256);
        let limit = self.rect.width().max(self.rect.height()) * JUMP;
        let mut out: Vec<Vec<Pos2>> = Vec::new();
        let mut run: Vec<Pos2> = Vec::new();
        for k in 0..=n {
            let p = a + (b - a) * (k as f64 / n as f64);
            let s = self.view.project(&self.cam, p, self.aspect, self.eye).map(|(x, y)| self.pos(x, y));
            match s {
                Some(s) if run.last().is_none_or(|l| l.distance(s) < limit) => run.push(s),
                _ => {
                    if run.len() > 1 {
                        out.push(std::mem::take(&mut run));
                    }
                    run.clear();
                    run.extend(s);
                }
            }
        }
        if run.len() > 1 {
            out.push(run);
        }
        out
    }

    /// Draws the world segment `a`–`b`.
    pub fn line(&self, painter: &Painter, a: V3, b: V3, stroke: Stroke) {
        for run in self.runs(a, b) {
            if run.len() == 2 {
                painter.line_segment([run[0], run[1]], stroke);
            } else {
                painter.add(egui::Shape::line(run, stroke));
            }
        }
    }

    /// `p` moved by the screen offset `delta` in the plane facing the camera (with `depth`:
    /// toward or away from the camera instead).
    fn drag(&self, p: V3, delta: Vec2, depth: bool) -> V3 {
        if self.linear() {
            let z = self.depth(p).max(1e-9);
            if depth {
                return p - self.cam.forward * (delta.y as f64 * z * 0.005);
            }
            let dx = delta.x as f64 * 2.0 * z * self.t * self.aspect / self.rect.width() as f64;
            let dy = -(delta.y as f64) * 2.0 * z * self.t / self.rect.height() as f64;
            return p + self.cam.right * dx + self.cam.up * dy;
        }
        let d = p - self.origin();
        let dist = d.length().max(1e-12);
        if depth {
            return p - d * (delta.y as f64 * 0.005);
        }
        // Solve the screen move for a move across the view ray (the projection's local scale
        // and turn at that point).
        let (r, u) = self.across(p);
        let eps = dist * 1e-3;
        let Some((ja, jb)) = self.jacobian(p, r, u, eps) else { return p };
        let det = (ja.x * jb.y - ja.y * jb.x) as f64;
        if det.abs() < 1e-9 {
            return p;
        }
        let (dx, dy) = (delta.x as f64, delta.y as f64);
        let a = (dx * jb.y as f64 - dy * jb.x as f64) / det;
        let b = (ja.x as f64 * dy - ja.y as f64 * dx) / det;
        p + (r * a + u * b) * eps
    }
}

/// The dial of the directional lights: center and radius.
pub fn dial(rect: Rect) -> (Pos2, f32) {
    let r = 34.0;
    (pos2(rect.right() - r - 14.0, rect.top() + r + 14.0), r)
}

/// Direction toward a directional light in view coordinates: right, up, toward the camera.
fn dial_coords(cam: &Camera, d: V3) -> (f64, f64, f64) {
    (d.dot(cam.right), d.dot(cam.up), -d.dot(cam.forward))
}

fn color32(c: [f32; 3], alpha: f32) -> Color32 {
    let g = |v: f32| (rmb_core::render::to_display(v / c.iter().cloned().fold(1.0, f32::max)).clamp(0.0, 1.0) * 255.0) as u8;
    Color32::from_rgba_unmultiplied(g(c[0]), g(c[1]), g(c[2]), (alpha * 255.0) as u8)
}

/// Spot cone rim point used as the angle handle.
fn rim_point(cam: &Camera, pos: V3, target: V3, angle: f64) -> V3 {
    let a = (target - pos).normalize();
    let len = (target - pos).length();
    let mut e = a.cross(cam.forward);
    if e.length() < 1e-6 {
        e = cam.right;
    }
    target + e.normalize() * (len * angle.clamp(0.1, 89.0).to_radians().tan())
}

/// Screen positions of the handles: the selected light's handles and the icons of all lights
/// (for selecting by click).
pub fn handles(scene: &Scene, selected: usize, projs: &[Proj], rect: Rect) -> Vec<(Handle, Pos2)> {
    let mut out = Vec::new();
    let (dc, dr) = dial(rect);
    if let Some(p) = projs.first() {
        for (i, l) in scene.lighting.lights.iter().enumerate().filter(|(_, l)| l.kind == LightKind::Directional) {
            let (x, y, _) = dial_coords(&p.cam, l.direction(&p.cam));
            out.push((Handle::Dial(i), dc + vec2(x as f32 * dr, -y as f32 * dr)));
        }
    }
    for proj in projs {
        let mut v = Vec::new();
        light_handles(scene, selected, proj, &mut v);
        // Each eye's handles only in its own image.
        out.extend(v.into_iter().filter(|(_, s)| proj.rect.contains(*s)));
    }
    out
}

/// The light handles of one eye's image.
fn light_handles(scene: &Scene, selected: usize, proj: &Proj, out: &mut Vec<(Handle, Pos2)>) {
    for (i, l) in scene.lighting.lights.iter().enumerate() {
        if l.kind == LightKind::Directional {
            continue;
        }
        if let Some(s) = proj.screen(l.position) {
            out.push((Handle::Position(i), s));
        }
        if i != selected {
            continue;
        }
        let len = ARROW_PX * proj.world_per_px(l.position);
        for (a, (e, _, _)) in AXES.iter().enumerate() {
            out.extend(proj.screen(l.position + *e * len).map(|s| (Handle::Axis(i, a), s)));
        }
        match l.kind {
            LightKind::Spot => {
                out.extend(proj.screen(l.target).map(|s| (Handle::Target(i), s)));
                out.extend(proj.screen(rim_point(&proj.cam, l.position, l.target, l.cone_angle)).map(|s| (Handle::Rim(i), s)));
            }
            LightKind::Area => {
                let (_, u, v) = rmb_core::render::area_axes(l);
                out.extend(proj.screen(l.target).map(|s| (Handle::Target(i), s)));
                out.extend(proj.screen(l.position + u + v).map(|s| (Handle::Corner(i), s)));
            }
            LightKind::Line => out.extend(proj.screen(l.target).map(|s| (Handle::Target(i), s))),
            _ => {}
        }
    }
}

/// The handle under `p` (the selected object's and light's handles first).
pub fn hit(handles: &[(Handle, Pos2)], p: Pos2, selected: usize) -> Option<Handle> {
    let other = |h: &Handle| object_of(*h).is_none() && light_of(*h) != selected;
    handles
        .iter()
        .filter(|(_, s)| s.distance(p) < 10.0)
        .min_by(|a, b| {
            let ka = (other(&a.0), a.1.distance(p));
            let kb = (other(&b.0), b.1.distance(p));
            ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(h, _)| *h)
}

/// The light a handle belongs to (`usize::MAX` for object handles).
pub fn light_of(h: Handle) -> usize {
    match h {
        Handle::Position(i) | Handle::Target(i) | Handle::Rim(i) | Handle::Corner(i) | Handle::Dial(i) | Handle::Axis(i, _) => i,
        Handle::ObjCenter(_) | Handle::ObjAxis(..) | Handle::ObjRing(..) | Handle::ObjScale(..) | Handle::ObjScaleAll(_) => usize::MAX,
    }
}

/// The composed object a handle belongs to.
pub fn object_of(h: Handle) -> Option<usize> {
    match h {
        Handle::ObjCenter(k) | Handle::ObjAxis(k, _) | Handle::ObjRing(k, _) | Handle::ObjScale(k, _) | Handle::ObjScaleAll(k) => Some(k),
        _ => None,
    }
}

/// The object's own axes in world coordinates (columns of its rotation).
fn own_axes(t: &rmb_core::compose::Transform) -> [V3; 3] {
    let r = t.rotation_matrix();
    std::array::from_fn(|a| v3(r[0][a], r[1][a], r[2][a]))
}

/// Points of the rotation ring about own axis `a` of an object at `p` (radius `rad`).
fn ring_points(axes: &[V3; 3], a: usize, p: V3, rad: f64) -> Vec<V3> {
    let (u, w) = (axes[(a + 1) % 3], axes[(a + 2) % 3]);
    (0..=RING_POINTS)
        .map(|i| {
            let t = i as f64 / RING_POINTS as f64 * std::f64::consts::TAU;
            p + (u * t.cos() + w * t.sin()) * rad
        })
        .collect()
}

/// The object index of the main fractal in object handles (its placement has handles like a
/// composed object's).
pub const MAIN: usize = usize::MAX;

/// Object index of boolean group `g` in object handles: [`GROUP`] + `g` (a group moves,
/// turns and scales all its members about their middle).
pub const GROUP: usize = usize::MAX - 1 - rmb_core::compose::MAX_GROUPS;

/// The group an object index of the handles stands for.
pub fn group_of(k: usize) -> Option<usize> {
    (GROUP..GROUP + rmb_core::compose::MAX_GROUPS).contains(&k).then(|| k - GROUP)
}

/// Placement and name of composed object `k`, of the main fractal ([`MAIN`]) or of a group
/// (its members' middle, world axes).
fn placement(scene: &Scene, k: usize) -> Option<(rmb_core::compose::Transform, String)> {
    if k == MAIN {
        return Some((scene.fractal.transform.clone(), "Main fractal".into()));
    }
    if let Some(g) = group_of(k) {
        let position = rmb_core::compose::group_center(scene, g)?;
        return Some((rmb_core::compose::Transform { position, ..Default::default() }, scene.groups.get(g)?.name.clone()));
    }
    scene.objects.get(k).map(|o| (o.transform.clone(), o.name.clone()))
}

fn placement_mut(scene: &mut Scene, k: usize) -> Option<&mut rmb_core::compose::Transform> {
    if k == MAIN {
        return Some(&mut scene.fractal.transform);
    }
    scene.objects.get_mut(k).map(|o| &mut o.transform)
}

/// Handles of composed object `k` (or the main fractal, [`MAIN`]) for `mode`.
pub fn object_handles(scene: &Scene, k: usize, projs: &[Proj], mode: GizmoMode) -> Vec<(Handle, Pos2)> {
    let mut out = Vec::new();
    for proj in projs {
        out.extend(eye_object_handles(scene, k, proj, mode).into_iter().filter(|(_, s)| proj.rect.contains(*s)));
    }
    out
}

/// The handles of object `k` in one eye's image.
fn eye_object_handles(scene: &Scene, k: usize, proj: &Proj, mode: GizmoMode) -> Vec<(Handle, Pos2)> {
    let Some((t, _)) = placement(scene, k) else { return Vec::new() };
    let t = &t;
    let p = t.position;
    let center = if mode == GizmoMode::Scale { Handle::ObjScaleAll(k) } else { Handle::ObjCenter(k) };
    let mut out: Vec<(Handle, Pos2)> = proj.screen(p).map(|s| (center, s)).into_iter().collect();
    let len = ARROW_PX * proj.world_per_px(p);
    let axes = own_axes(t);
    match mode {
        GizmoMode::Move => {
            for (a, (e, _, _)) in AXES.iter().enumerate() {
                out.extend(proj.screen(p + *e * len).map(|s| (Handle::ObjAxis(k, a), s)));
            }
        }
        GizmoMode::Rotate => {
            for a in 0..3 {
                out.extend(ring_points(&axes, a, p, len * RING).into_iter().filter_map(|q| proj.screen(q).map(|s| (Handle::ObjRing(k, a), s))));
            }
        }
        // Groups scale only as a whole (stretching turned members would shear them).
        GizmoMode::Scale if group_of(k).is_some() => {}
        GizmoMode::Scale => {
            for (a, e) in axes.iter().enumerate() {
                out.extend(proj.screen(p + *e * len).map(|s| (Handle::ObjScale(k, a), s)));
            }
        }
    }
    out
}

/// Rows of the rotation by `angle` (radians) about the unit axis `e` (Rodrigues).
fn axis_rotation(e: V3, angle: f64) -> [[f64; 3]; 3] {
    let (s, c) = angle.sin_cos();
    let t = 1.0 - c;
    [
        [c + e.x * e.x * t, e.x * e.y * t - e.z * s, e.x * e.z * t + e.y * s],
        [e.y * e.x * t + e.z * s, c + e.y * e.y * t, e.y * e.z * t - e.x * s],
        [e.z * e.x * t - e.y * s, e.z * e.y * t + e.x * s, c + e.z * e.z * t],
    ]
}

fn mat_mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}

/// Applies a drag of an object handle (pointer now at `pointer`, moved by `delta`).
fn apply_object(h: Handle, t: &mut rmb_core::compose::Transform, proj: &Proj, pointer: Pos2, delta: Vec2, depth: bool) {
    let p = t.position;
    match h {
        Handle::ObjAxis(_, a) => t.position = along_axis(proj, p, a, delta),
        Handle::ObjCenter(_) => t.position = proj.drag(p, delta, depth),
        Handle::ObjRing(_, a) => {
            let Some(c) = proj.screen(p) else { return };
            // Turn by the pointer's angle change around the center (counterclockwise on screen
            // is a positive turn about an axis that points toward the camera).
            let angle = |q: Pos2| (-(q.y - c.y) as f64).atan2((q.x - c.x) as f64);
            let mut da = angle(pointer) - angle(pointer - delta);
            if da > std::f64::consts::PI {
                da -= std::f64::consts::TAU;
            } else if da < -std::f64::consts::PI {
                da += std::f64::consts::TAU;
            }
            let e = own_axes(t)[a];
            let sign = if e.dot(proj.cam.position - p) >= 0.0 { 1.0 } else { -1.0 };
            let r = mat_mul(&axis_rotation(e, da * sign), &t.rotation_matrix());
            t.set_rotation_matrix(r);
        }
        Handle::ObjScale(_, a) => {
            let len = ARROW_PX * proj.world_per_px(p);
            let e = own_axes(t)[a];
            if let (Some(s0), Some(s1)) = (proj.screen(p), proj.screen(p + e * len))
                && (s1 - s0).length_sq() > 1.0
            {
                let sd = s1 - s0;
                let f = (1.0 + (delta.dot(sd) / sd.length_sq()) as f64).clamp(0.2, 5.0);
                t.stretch[a] = (t.stretch[a] * f).clamp(1e-3, 1e3);
            }
        }
        Handle::ObjScaleAll(_) => {
            let f = (((delta.x - delta.y) * 0.01) as f64).exp();
            t.scale = (t.scale * f).clamp(1e-4, 1e4);
        }
        _ => {}
    }
}

/// `p` moved along world axis `a` by the part of the mouse move in that axis's screen direction.
fn along_axis(proj: &Proj, p: V3, a: usize, delta: Vec2) -> V3 {
    let e = AXES[a].0;
    let len = ARROW_PX * proj.world_per_px(p);
    match (proj.screen(p), proj.screen(p + e * len)) {
        (Some(p0), Some(p1)) if (p1 - p0).length_sq() > 1.0 => {
            let sd = p1 - p0;
            p + e * (len * (delta.dot(sd) / sd.length_sq()) as f64)
        }
        _ => p,
    }
}

/// Applies a drag of `h` by `delta` (pointer now at `pointer`).
pub fn apply(h: Handle, scene: &mut Scene, proj: &Proj, rect: Rect, pointer: Pos2, delta: Vec2, depth: bool) {
    let cam = proj.cam.clone();
    if let Some(k) = object_of(h) {
        if let Some(g) = group_of(k) {
            // The members follow what the drag does to the group's own placement.
            let Some((t0, _)) = placement(scene, k) else { return };
            let mut t = t0.clone();
            apply_object(h, &mut t, proj, pointer, delta, depth);
            rmb_core::compose::place_group(scene, g, t0.position, t.position - t0.position, t.rotation_matrix(), t.scale / t0.scale);
        } else if let Some(t) = placement_mut(scene, k) {
            apply_object(h, t, proj, pointer, delta, depth);
        }
        return;
    }
    let Some(l) = scene.lighting.lights.get_mut(light_of(h)) else { return };
    match h {
        Handle::Position(_) => {
            let p = proj.drag(l.position, delta, depth);
            // Spot and area lights keep aiming at the same point; a line moves as a whole.
            if l.kind == LightKind::Line {
                l.target += p - l.position;
            }
            l.position = p;
        }
        Handle::Target(_) => l.target = proj.drag(l.target, delta, depth),
        Handle::Axis(_, a) => {
            let mv = along_axis(proj, l.position, a, delta) - l.position;
            l.position += mv;
            if l.kind == LightKind::Line {
                l.target += mv;
            }
        }
        Handle::ObjCenter(_) | Handle::ObjAxis(..) | Handle::ObjRing(..) | Handle::ObjScale(..) | Handle::ObjScaleAll(_) => {}
        Handle::Rim(_) => {
            let q = proj.drag(rim_point(&cam, l.position, l.target, l.cone_angle), delta, false);
            let a = (l.target - l.position).normalize();
            let along = (q - l.position).dot(a);
            let off = (q - l.position - a * along).length();
            if along > 0.0 {
                l.cone_angle = off.atan2(along).to_degrees().clamp(0.5, 89.0);
            }
        }
        Handle::Corner(_) => {
            let (_, u, v) = rmb_core::render::area_axes(l);
            let q = proj.drag(l.position + u + v, delta, false) - l.position;
            let (uh, vh) = (u.normalize(), v.normalize());
            l.width = (2.0 * q.dot(uh).abs()).max(1e-6);
            l.height = (2.0 * q.dot(vh).abs()).max(1e-6);
        }
        Handle::Dial(_) => {
            let (c, r) = dial(rect);
            let (mut x, mut y) = (((pointer.x - c.x) / r) as f64, (-(pointer.y - c.y) / r) as f64);
            let len = (x * x + y * y).sqrt();
            if len > 1.0 {
                x /= len;
                y /= len;
            }
            let (_, _, z0) = dial_coords(&cam, l.direction(&cam));
            let z = (1.0 - x * x - y * y).max(0.0).sqrt() * if z0 < 0.0 { -1.0 } else { 1.0 };
            if l.camera_relative {
                l.elevation = y.clamp(-1.0, 1.0).asin().to_degrees();
                l.azimuth = x.atan2(z).to_degrees();
            } else {
                let d = cam.right * x + cam.up * y - cam.forward * z;
                l.elevation = d.z.clamp(-1.0, 1.0).asin().to_degrees();
                l.azimuth = d.y.atan2(d.x).to_degrees();
            }
        }
    }
}

/// Draws all light gizmos; `hover` is the handle under the pointer.
pub fn draw(painter: &Painter, scene: &Scene, selected: usize, projs: &[Proj], rect: Rect, hover: Option<Handle>) {
    let Some(first) = projs.first() else { return };
    let clipped = painter.with_clip_rect(rect);
    for proj in projs {
        draw_eye(&painter.with_clip_rect(proj.rect.intersect(rect)), scene, selected, proj, hover);
    }
    let painter = clipped;
    let cam = &first.cam;
    let lights = &scene.lighting.lights;
    // Directional lights on the dial (once: they do not depend on the eye).
    if lights.iter().any(|l| l.kind == LightKind::Directional) {
        let (c, r) = dial(rect);
        painter.circle(c, r, Color32::from_black_alpha(110), Stroke::new(1.0, Color32::from_white_alpha(70)));
        painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], Stroke::new(1.0, Color32::from_white_alpha(30)));
        painter.line_segment([c - vec2(0.0, r), c + vec2(0.0, r)], Stroke::new(1.0, Color32::from_white_alpha(30)));
        for (i, l) in lights.iter().enumerate().filter(|(_, l)| l.kind == LightKind::Directional) {
            let (x, y, z) = dial_coords(cam, l.direction(cam));
            let p = c + vec2(x as f32 * r, -y as f32 * r);
            let col = color32(l.color, if l.enabled { 1.0 } else { 0.35 });
            let sel = i == selected;
            let rad = if hover == Some(Handle::Dial(i)) { 7.0 } else if sel { 6.0 } else { 4.5 };
            let ring = Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { theme::ACCENT } else { Color32::BLACK });
            if z >= 0.0 {
                painter.circle(p, rad, col, ring);
            } else {
                painter.circle_stroke(p, rad, Stroke::new(2.0, col));
                painter.circle_stroke(p, rad + 1.5, ring);
            }
            if sel {
                painter.line_segment([c, p], Stroke::new(1.0, col));
            }
        }
    }
}

/// The light gizmos in one eye's image (`painter` clipped to it).
fn draw_eye(painter: &Painter, scene: &Scene, selected: usize, proj: &Proj, hover: Option<Handle>) {
    let cam = &proj.cam;
    let lights = &scene.lighting.lights;
    for (i, l) in lights.iter().enumerate() {
        if l.kind == LightKind::Directional {
            continue;
        }
        let sel = i == selected;
        let alpha = if l.enabled { 1.0 } else { 0.35 };
        let col = color32(l.color, alpha);
        let wire = Stroke::new(if sel { 1.6 } else { 1.0 }, color32(l.color, alpha * if sel { 0.95 } else { 0.6 }));
        let seg = |a: V3, b: V3, s: Stroke| proj.line(painter, a, b, s);
        match l.kind {
            LightKind::Spot => {
                let a = (l.target - l.position).normalize();
                let len = (l.target - l.position).length();
                let rad = len * l.cone_angle.clamp(0.1, 89.0).to_radians().tan();
                let e1 = if a.z.abs() < 0.99 { a.cross(v3(0.0, 0.0, 1.0)) } else { a.cross(v3(1.0, 0.0, 0.0)) }.normalize();
                let e2 = a.cross(e1);
                let ring: Vec<V3> = (0..=32).map(|k| {
                    let w = k as f64 / 32.0 * std::f64::consts::TAU;
                    l.target + e1 * (rad * w.cos()) + e2 * (rad * w.sin())
                })
                .collect();
                for w in ring.windows(2) {
                    seg(w[0], w[1], wire);
                }
                for k in [0, 8, 16, 24] {
                    seg(l.position, ring[k], wire);
                }
                seg(l.position, l.target, Stroke::new(1.0, Color32::from_white_alpha(90)));
            }
            LightKind::Area => {
                let (n, u, v) = rmb_core::render::area_axes(l);
                let c = l.position;
                let corners = [c + u + v, c - u + v, c - u - v, c + u - v];
                let pts: Vec<Pos2> = corners.iter().filter_map(|p| proj.screen(*p)).collect();
                if pts.len() == 4 && proj.linear() {
                    // Lit side toward the camera: filled; the back side only outlined.
                    let front = n.dot(cam.position - c) > 0.0;
                    let fill = if front { color32(l.color, 0.35 * alpha) } else { Color32::TRANSPARENT };
                    painter.add(egui::Shape::convex_polygon(pts.clone(), fill, wire));
                } else {
                    // Curved projections: the outline only.
                    for k in 0..4 {
                        seg(corners[k], corners[(k + 1) % 4], wire);
                    }
                }
                let reach = u.length().max(v.length()).max(1e-6) * 1.2;
                seg(c, c + n * reach, wire);
                seg(c, l.target, Stroke::new(1.0, Color32::from_white_alpha(60)));
            }
            LightKind::Line => {
                seg(l.position, l.target, Stroke::new(if sel { 4.0 } else { 3.0 }, col));
            }
            _ => {}
        }
        // Icon at the position.
        if let Some(p) = proj.screen(l.position) {
            let r = if hover == Some(Handle::Position(i)) { 8.0 } else { 6.0 };
            for k in 0..8 {
                let w = k as f32 * std::f32::consts::TAU / 8.0;
                let dir = vec2(w.cos(), w.sin());
                painter.line_segment([p + dir * (r + 2.0), p + dir * (r + 6.0)], Stroke::new(1.5, col));
            }
            painter.circle(p, r, col, Stroke::new(if sel { 2.0 } else { 1.0 }, if sel { theme::ACCENT } else { Color32::BLACK }));
        }
    }
    // Selected positional light: a dashed line down to the ground (z = 0) with a mark there,
    // and the move arrows along the world axes.
    if let Some(l) = lights.get(selected).filter(|l| l.kind.positional()) {
        drop_line(painter, proj, l.position);
        let hot = match hover {
            Some(Handle::Axis(i, a)) if i == selected => Some(a),
            _ => None,
        };
        move_arrows(painter, proj, l.position, hot);
    }
    // Handles of the selected light.
    let mut hs = Vec::new();
    light_handles(scene, selected, proj, &mut hs);
    for (h, p) in hs {
        if light_of(h) != selected || matches!(h, Handle::Position(_) | Handle::Dial(_) | Handle::Axis(..)) {
            continue;
        }
        let r = if hover == Some(h) { 7.0 } else { 5.0 };
        match h {
            Handle::Target(_) => {
                let pts = vec![p + vec2(0.0, -r), p + vec2(r, 0.0), p + vec2(0.0, r), p + vec2(-r, 0.0)];
                painter.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::new(1.0, Color32::BLACK)));
            }
            _ => {
                painter.rect_filled(Rect::from_center_size(p, vec2(r * 1.6, r * 1.6)), 1.0, Color32::WHITE);
                painter.rect_stroke(Rect::from_center_size(p, vec2(r * 1.6, r * 1.6)), 1.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
            }
        }
    }
}

/// A dashed line from `p` down to the ground (z = 0) with a ring there.
fn drop_line(painter: &Painter, proj: &Proj, p: V3) {
    let ground = v3(p.x, p.y, 0.0);
    let runs = proj.runs(p, ground);
    if runs.is_empty() {
        return;
    }
    let dash = Stroke::new(1.0, Color32::from_white_alpha(140));
    for run in &runs {
        painter.extend(egui::Shape::dashed_line(run, dash, 5.0, 4.0));
    }
    let r = 0.04 * proj.world_per_px(ground) * 150.0;
    let ring: Vec<V3> = (0..=24)
        .map(|k| {
            let w = k as f64 / 24.0 * std::f64::consts::TAU;
            ground + v3(r * w.cos(), r * w.sin(), 0.0)
        })
        .collect();
    for w in ring.windows(2) {
        proj.line(painter, w[0], w[1], Stroke::new(1.2, Color32::from_white_alpha(160)));
    }
}

/// The x/y/z move arrows at `p` (`hot`: the hovered one).
fn move_arrows(painter: &Painter, proj: &Proj, p: V3, hot: Option<usize>) {
    let len = ARROW_PX * proj.world_per_px(p);
    let Some(p0) = proj.screen(p) else { return };
    for (a, (e, col, name)) in AXES.iter().enumerate() {
        let Some(p1) = proj.screen(p + *e * len).filter(|p1| p1.distance(p0) < 4.0 * ARROW_PX as f32) else { continue };
        let hot = hot == Some(a);
        let w = if hot { 3.5 } else { 2.0 };
        painter.line_segment([p0, p1], Stroke::new(w, *col));
        let dir = (p1 - p0).normalized();
        let side = vec2(-dir.y, dir.x);
        let head = if hot { 11.0 } else { 9.0 };
        painter.add(egui::Shape::convex_polygon(vec![p1 + dir * head, p1 + side * head * 0.45, p1 - side * head * 0.45], *col, Stroke::NONE));
        painter.text(p1 + dir * (head + 7.0), egui::Align2::CENTER_CENTER, *name, egui::FontId::proportional(11.0), *col);
    }
}

/// Draws the gizmo of composed object `k` for `mode`.
pub fn draw_object(painter: &Painter, scene: &Scene, k: usize, projs: &[Proj], rect: Rect, hover: Option<Handle>, mode: GizmoMode) {
    for proj in projs {
        draw_object_eye(&painter.with_clip_rect(proj.rect.intersect(rect)), scene, k, proj, hover, mode);
    }
}

/// The gizmo of object `k` in one eye's image (`painter` clipped to it).
fn draw_object_eye(painter: &Painter, scene: &Scene, k: usize, proj: &Proj, hover: Option<Handle>, mode: GizmoMode) {
    let Some((t, name)) = placement(scene, k) else { return };
    let p = t.position;
    drop_line(painter, proj, p);
    let len = ARROW_PX * proj.world_per_px(p);
    let axes = own_axes(&t);
    match mode {
        GizmoMode::Move => {
            let hot = match hover {
                Some(Handle::ObjAxis(i, a)) if i == k => Some(a),
                _ => None,
            };
            move_arrows(painter, proj, p, hot);
        }
        GizmoMode::Rotate => {
            let to_cam = proj.cam.position - p;
            for (a, &(_, col, _)) in AXES.iter().enumerate() {
                let hot = hover == Some(Handle::ObjRing(k, a));
                let pts = ring_points(&axes, a, p, len * RING);
                for w in pts.windows(2) {
                    // The far half of the ring is dimmer.
                    let front = ((w[0] + w[1]) * 0.5 - p).dot(to_cam) >= 0.0;
                    let c = if front { col } else { col.gamma_multiply(0.35) };
                    proj.line(painter, w[0], w[1], Stroke::new(if hot { 3.5 } else { 2.0 }, c));
                }
            }
        }
        GizmoMode::Scale if group_of(k).is_some() => {}
        GizmoMode::Scale => {
            let Some(p0) = proj.screen(p) else { return };
            for (a, e) in axes.iter().enumerate() {
                let Some(p1) = proj.screen(p + *e * len).filter(|p1| p1.distance(p0) < 4.0 * ARROW_PX as f32) else { continue };
                let hot = hover == Some(Handle::ObjScale(k, a));
                let col = AXES[a].1;
                painter.line_segment([p0, p1], Stroke::new(if hot { 3.5 } else { 2.0 }, col));
                let r = if hot { 6.0 } else { 4.5 };
                painter.rect_filled(Rect::from_center_size(p1, vec2(r * 2.0, r * 2.0)), 1.0, col);
                let dir = (p1 - p0).normalized();
                painter.text(p1 + dir * (r + 9.0), egui::Align2::CENTER_CENTER, AXES[a].2, egui::FontId::proportional(11.0), col);
            }
        }
    }
    if let Some(s) = proj.screen(p) {
        let r = if hover == Some(Handle::ObjCenter(k)) || hover == Some(Handle::ObjScaleAll(k)) { 7.0 } else { 5.5 };
        painter.rect_filled(Rect::from_center_size(s, vec2(r * 2.0, r * 2.0)), 2.0, theme::ACCENT);
        painter.rect_stroke(Rect::from_center_size(s, vec2(r * 2.0, r * 2.0)), 2.0, Stroke::new(1.0, Color32::BLACK), egui::StrokeKind::Outside);
        painter.text(s + vec2(r + 6.0, -r - 4.0), egui::Align2::LEFT_BOTTOM, name, egui::FontId::proportional(11.0), theme::TEXT);
    }
}

/// Hover text for a handle.
pub fn tip(h: Handle, scene: &Scene) -> String {
    if let Some(k) = object_of(h) {
        let name = placement(scene, k).map_or(String::new(), |(_, n)| n);
        let group = group_of(k).is_some();
        return match h {
            Handle::ObjAxis(_, a) => format!("{name}: drag to move along {}", AXES[a].2),
            Handle::ObjRing(_, a) if group => format!("{name}: drag around the middle to turn all its members about the {} axis", AXES[a].2),
            Handle::ObjScaleAll(_) if group => format!("{name}: drag right or up to make the whole group larger, left or down smaller"),
            Handle::ObjRing(_, a) => format!("{name}: drag around the center to turn about its own {} axis", AXES[a].2),
            Handle::ObjScale(_, a) => format!("{name}: drag to stretch along its own {} axis", AXES[a].2),
            Handle::ObjScaleAll(_) => format!("{name}: drag right or up to make it larger, left or down smaller"),
            _ => format!("{name}: drag to move, Shift: toward or away from the camera"),
        } + "; Ctrl or Alt: ten times finer";
    }
    let kind = scene.lighting.lights.get(light_of(h)).map(|l| l.kind).unwrap_or_default();
    let n = light_of(h) + 1;
    match h {
        Handle::Position(_) => format!("Light {n} ({}): drag to move, Shift: toward or away from the camera, Ctrl or Alt: ten times finer", kind.label()),
        Handle::Target(_) if kind == LightKind::Line => format!("Light {n}: other end of the line"),
        Handle::Target(_) => format!("Light {n}: the point it faces (drag; Shift: depth)"),
        Handle::Rim(_) => format!("Light {n}: drag to widen or narrow the cone"),
        Handle::Corner(_) => format!("Light {n}: drag to resize the rectangle"),
        Handle::Dial(_) => format!("Light {n} (directional): drag to turn it; filled = shines from the camera's side"),
        Handle::Axis(_, a) => format!("Light {n}: drag to move along {}", AXES[a].2),
        Handle::ObjCenter(_) | Handle::ObjAxis(..) | Handle::ObjRing(..) | Handle::ObjScale(..) | Handle::ObjScaleAll(_) => String::new(),
    }
}

/// The light's position as text (shown while dragging).
pub fn position_text(h: Handle, scene: &Scene) -> Option<String> {
    if let Some(k) = object_of(h) {
        let (t, _) = placement(scene, k)?;
        let p = t.position;
        if group_of(k).is_some() {
            return Some(format!("middle x {:.3}  y {:.3}  z {:.3}", p.x, p.y, p.z));
        }
        return Some(match h {
            Handle::ObjRing(..) => format!("turn x {:.1}°  y {:.1}°  z {:.1}°", t.rotation[0], t.rotation[1], t.rotation[2]),
            Handle::ObjScale(..) | Handle::ObjScaleAll(_) => format!("scale {:.3}  stretch {:.3} × {:.3} × {:.3}", t.scale, t.stretch[0], t.stretch[1], t.stretch[2]),
            _ => format!("x {:.3}  y {:.3}  z {:.3}", p.x, p.y, p.z),
        });
    }
    let l = scene.lighting.lights.get(light_of(h))?;
    match h {
        Handle::Position(_) | Handle::Axis(..) if l.kind.positional() => Some(format!("x {:.3}  y {:.3}  z {:.3}", l.position.x, l.position.y, l.position.z)),
        Handle::Target(_) => Some(format!("x {:.3}  y {:.3}  z {:.3}", l.target.x, l.target.y, l.target.z)),
        Handle::Rim(_) => Some(format!("cone {:.1}°", l.cone_angle)),
        Handle::Corner(_) => Some(format!("{:.3} × {:.3}", l.width, l.height)),
        Handle::Dial(_) => Some(format!("azimuth {:.1}°  elevation {:.1}°", l.azimuth, l.elevation)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Orientation guides: ground grid with the axes, and the axis cross in the corner.

/// Draws the ground grid (plane z = 0) around the camera's spot on it, the x and y axes on
/// it and the z axis through the origin.
/// The box of the mesh and voxel export (corners `lo`, `hi`) as a wire frame.
pub fn draw_box(painter: &Painter, projs: &[Proj], rect: Rect, lo: V3, hi: V3) {
    let c = |i: usize| V3 { x: if i & 1 == 0 { lo.x } else { hi.x }, y: if i & 2 == 0 { lo.y } else { hi.y }, z: if i & 4 == 0 { lo.z } else { hi.z } };
    let stroke = Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 200, 80, 220));
    for proj in projs {
        let painter = painter.with_clip_rect(proj.rect.intersect(rect));
        for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
            proj.line(&painter, c(a), c(b), stroke);
        }
    }
}

pub fn draw_grid(painter: &Painter, projs: &[Proj], rect: Rect) {
    for proj in projs {
        grid_eye(&painter.with_clip_rect(proj.rect.intersect(rect)), proj);
    }
}

/// The ground grid in one eye's image (`painter` clipped to it).
fn grid_eye(painter: &Painter, proj: &Proj) {
    let cam = &proj.cam;
    // Spacing by the camera's height above the plane (or its distance to the origin).
    let h = cam.position.z.abs().max(cam.position.length() * 0.05).max(1e-9);
    let unit = 10f64.powf(h.log10().round());
    let minor = unit / 10.0;
    let (cx, cy) = ((cam.position.x / unit).round() * unit, (cam.position.y / unit).round() * unit);
    let line = |a: V3, b: V3, alpha: u8, w: f32, col: Color32| proj.line(painter, a, b, Stroke::new(w, col.gamma_multiply(alpha as f32 / 255.0)));
    let gray = Color32::from_gray(200);
    // Fine lines near the camera, unit lines farther out.
    for (step, n, alpha) in [(minor, 30i64, 40u8), (unit, 15, 70)] {
        let ext = step * n as f64;
        for k in -n..=n {
            let off = k as f64 * step;
            let x = cx + off;
            let y = cy + off;
            if step == minor && (x / unit - (x / unit).round()).abs() < 1e-6 {
                continue;
            }
            let fade = (1.0 - (k.abs() as f64 / n as f64)).powf(0.7);
            let a = (alpha as f64 * fade) as u8;
            if x.abs() > 1e-9 * unit {
                line(v3(x, cy - ext, 0.0), v3(x, cy + ext, 0.0), a, 1.0, gray);
            }
            if y.abs() > 1e-9 * unit {
                line(v3(cx - ext, y, 0.0), v3(cx + ext, y, 0.0), a, 1.0, gray);
            }
        }
    }
    let far = unit * 15.0;
    line(v3(cx - far, 0.0, 0.0), v3(cx + far, 0.0, 0.0), 200, 1.5, AXES[0].1);
    line(v3(0.0, cy - far, 0.0), v3(0.0, cy + far, 0.0), 200, 1.5, AXES[1].1);
    line(v3(0.0, 0.0, -far * 0.2), v3(0.0, 0.0, far * 0.2), 160, 1.5, AXES[2].1);
}

/// Center and radius of the axis cross (bottom right of the view).
fn triad_area(rect: Rect) -> (Pos2, f32) {
    let r = 30.0;
    (pos2(rect.right() - r - 18.0, rect.bottom() - r - 18.0), r)
}

/// Screen tips of the axis cross: (axis index, sign, position).
fn triad_tips(cam: &Camera, rect: Rect) -> Vec<(usize, f64, Pos2)> {
    let (c, r) = triad_area(rect);
    let mut tips = Vec::new();
    for (a, (e, _, _)) in AXES.iter().enumerate() {
        for sign in [1.0, -1.0] {
            let d = *e * sign;
            tips.push((a, sign, c + vec2(d.dot(cam.right) as f32 * r, -(d.dot(cam.up) as f32) * r)));
        }
    }
    tips
}

/// Draws the axis cross: where the world axes point from this view (the labelled ends are the
/// positive directions; click one to look along it).
pub fn draw_triad(painter: &Painter, cam: &Camera, rect: Rect, hover: Option<(usize, f64)>) {
    let (c, r) = triad_area(rect);
    painter.circle_filled(c, r + 12.0, Color32::from_black_alpha(90));
    // Far ends first, so the near ones are drawn on top.
    let mut tips = triad_tips(cam, rect);
    tips.sort_by(|a, b| {
        let da = (AXES[a.0].0 * a.1).dot(cam.forward);
        let db = (AXES[b.0].0 * b.1).dot(cam.forward);
        db.total_cmp(&da)
    });
    for (a, sign, p) in tips {
        let col = AXES[a].1;
        let hot = hover == Some((a, sign));
        if sign > 0.0 {
            painter.line_segment([c, p], Stroke::new(2.0, col));
            painter.circle(p, if hot { 9.0 } else { 7.5 }, col, Stroke::new(if hot { 2.0 } else { 0.0 }, Color32::WHITE));
            painter.text(p, egui::Align2::CENTER_CENTER, AXES[a].2, egui::FontId::proportional(10.0), Color32::BLACK);
        } else {
            painter.circle(p, if hot { 7.0 } else { 5.0 }, col.gamma_multiply(0.35), Stroke::new(1.0, col));
        }
    }
}

/// The axis end of the cross under `p`: (axis index, sign).
pub fn triad_hit(cam: &Camera, rect: Rect, p: Pos2) -> Option<(usize, f64)> {
    triad_tips(cam, rect).into_iter().filter(|t| t.2.distance(p) < 10.0).min_by(|a, b| a.2.distance(p).total_cmp(&b.2.distance(p))).map(|(a, s, _)| (a, s))
}

/// Points the camera along an axis: from the `sign` side of axis `a` toward `target`, at the
/// same distance.
pub fn look_along(cam: &mut Camera, a: usize, sign: f64, target: V3) {
    let dist = (cam.position - target).length().max(1e-9);
    let e = AXES[a].0 * sign;
    cam.position = target + e * dist;
    // Top and bottom views keep +y up on the screen, the others +z.
    let up = if a == 2 { v3(0.0, 1.0, 0.0) } else { v3(0.0, 0.0, 1.0) };
    cam.look_at(target, up);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmb_core::scene::StereoMode;

    fn scene(projection: Projection, stereo: StereoMode) -> Scene {
        let mut s = Scene::default();
        s.camera.position = v3(0.0, -3.0, 0.5);
        s.camera.look_at(V3::ZERO, v3(0.0, 0.0, 1.0));
        s.view.projection = projection;
        s.view.stereo = stereo;
        s.view.convergence = 3.0;
        (s.width, s.height) = (800, 400);
        s
    }

    const RECT: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(800.0, 400.0) };

    #[test]
    fn eyes_get_their_half_of_the_view() {
        let s = scene(Projection::Perspective, StereoMode::SideBySide);
        let projs = Proj::views(&s, RECT);
        assert_eq!(projs.len(), 2);
        assert_eq!(projs[0].rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 400.0)));
        // The point the camera looks at is in the middle of each half, shifted by the parallax
        // (behind the convergence distance: the left eye sees it farther left).
        let target = s.camera.position + s.camera.forward * 6.0;
        let (l, r) = (projs[0].screen(target).unwrap(), projs[1].screen(target).unwrap());
        assert!((l.x - 200.0).abs() < 20.0 && (r.x - 600.0).abs() < 20.0 && l.x - 200.0 < r.x - 600.0, "{l:?} {r:?}");
        assert_eq!(Proj::at(&projs, pos2(700.0, 100.0)).unwrap().rect, projs[1].rect);
        // Anaglyphs: one view, the center camera.
        assert_eq!(Proj::views(&scene(Projection::Perspective, StereoMode::Anaglyph), RECT).len(), 1);
    }

    #[test]
    fn lines_bend_and_break_at_the_seam() {
        let s = scene(Projection::Panorama, StereoMode::Off);
        let p = &Proj::views(&s, RECT)[0];
        let (c, f, r) = (s.camera.position, s.camera.forward, s.camera.right);
        // A line passing behind the camera crosses the seam: two runs.
        assert_eq!(p.runs(c - f * 2.0 - r * 2.0, c - f * 2.0 + r * 2.0).len(), 2);
        // A line in front stays one curved run.
        let (a, b) = (c + f * 2.0 - r * 2.0, c + f * 2.0 + r * 2.0);
        let runs = p.runs(a, b);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].len() > 10);
        // The perspective keeps straight lines as two points.
        let q = &Proj::views(&scene(Projection::Perspective, StereoMode::Off), RECT)[0];
        assert_eq!(q.runs(a, b).iter().map(Vec::len).collect::<Vec<_>>(), vec![2]);
    }

    #[test]
    fn drags_follow_the_pointer_in_curved_projections() {
        for (projection, stereo) in [(Projection::Fisheye, StereoMode::Off), (Projection::Panorama, StereoMode::OverUnder), (Projection::HalfPanorama, StereoMode::SideBySide)] {
            let s = scene(projection, stereo);
            for p in Proj::views(&s, RECT) {
                let pt = v3(0.3, 0.2, 0.4);
                let before = p.screen(pt).unwrap();
                let after = p.screen(p.drag(pt, vec2(6.0, -4.0), false)).unwrap();
                assert!(((after - before) - vec2(6.0, -4.0)).length() < 0.3, "{projection:?}: {:?}", after - before);
                assert!(p.world_per_px(pt) > 0.0);
            }
        }
    }
}
