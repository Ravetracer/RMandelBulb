// SPDX-License-Identifier: LGPL-2.1-or-later

//! Fractal formulas: the formula language, its compilers and the built-in library.

pub mod cpu;
pub mod jit;
pub mod lang;
pub mod m3f;
pub mod wgsl;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};

pub use lang::{Alias, DeKind, FormulaDef, LangError, ParamDef, ParamKind};

/// Built-in formula sources (file name, source).
const BUILTIN: &[(&str, &str)] = &[
    ("bulbs.mbf", include_str!("lib/bulbs.mbf")),
    ("boxes.mbf", include_str!("lib/boxes.mbf")),
    ("kleinian.mbf", include_str!("lib/kleinian.mbf")),
    ("ifs.mbf", include_str!("lib/ifs.mbf")),
    ("hypercomplex.mbf", include_str!("lib/hypercomplex.mbf")),
    ("transforms.mbf", include_str!("lib/transforms.mbf")),
    // Mandelbulb3D formulas translated from their machine code (`rmb-cli m3f`).
    ("mb3d_builtin.mbf", include_str!("lib/mb3d_builtin.mbf")),
    ("mb3d.mbf", include_str!("lib/mb3d.mbf")),
];

/// A library formula: definition plus its CPU compilation.
pub struct Formula {
    pub def: FormulaDef,
    pub cpu: cpu::CpuFormula,
    /// Where it came from (built-in file name, user file path, "scene" or "editor").
    pub source: String,
    /// Its source text (the `formula` block).
    pub text: String,
    /// One of the formulas that come with the program (unchanged).
    pub builtin: bool,
}

impl Formula {
    /// Hash of the source text: identifies the generated code (a changed formula of the same
    /// name compiles a new shader).
    pub fn text_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.text.hash(&mut h);
        h.finish()
    }
}

/// All known formulas, by name.
#[derive(Clone)]
pub struct Library {
    formulas: Vec<Arc<Formula>>,
    by_name: HashMap<String, usize>,
    /// Lower-case aliases (MB3D names) to formula index.
    by_alias: HashMap<String, usize>,
    /// Problems while loading user formulas.
    pub errors: Vec<String>,
}

impl Library {
    fn builtin() -> Self {
        let mut lib = Library { formulas: Vec::new(), by_name: HashMap::new(), by_alias: HashMap::new(), errors: Vec::new() };
        for (file, src) in BUILTIN {
            match lang::parse_library_texts(src) {
                Ok(defs) => defs.into_iter().for_each(|(d, t)| lib.add(d, file, t, true)),
                // Built-in sources are covered by tests; report instead of panicking.
                Err(e) => lib.errors.push(format!("{file}: {e}")),
            }
        }
        lib
    }

    fn add(&mut self, def: FormulaDef, source: &str, text: String, builtin: bool) {
        let cpu = cpu::CpuFormula::compile(&def);
        let name = def.name.clone();
        let aliases: Vec<String> = def.aliases.iter().map(|a| &a.name).chain(std::iter::once(&def.name)).map(|a| a.to_lowercase()).collect();
        let f = Arc::new(Formula { def, cpu, source: source.to_string(), text, builtin });
        let idx = match self.by_name.get(&name) {
            Some(i) => {
                self.formulas[*i] = f;
                *i
            }
            None => {
                self.formulas.push(f);
                self.formulas.len() - 1
            }
        };
        for a in aliases {
            self.by_alias.insert(a, idx);
        }
        self.by_name.insert(name, idx);
    }

    /// Loads user formula files from a folder: Mandelbulb3D formulas (`*.m3f`, category
    /// [`IMPORTED_CATEGORY`], skipped where a built-in has the name) first, then formula files
    /// (`*.mbf`), which may replace built-ins.
    pub fn load_dir(&mut self, dir: &std::path::Path) {
        for (p, e) in self.load_m3f_files(&m3f_files_in(dir)).failed {
            self.errors.push(format!("{}: {e}", p.display()));
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "mbf")).collect();
        paths.sort();
        for p in paths {
            match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|s| lang::parse_library_texts(&s).map_err(|e| e.to_string())) {
                Ok(defs) => defs.into_iter().for_each(|(d, t)| self.add(d, &p.display().to_string(), t, false)),
                Err(e) => self.errors.push(format!("{}: {e}", p.display())),
            }
        }
    }

    /// Translates Mandelbulb3D formula files and adds those that translate, in the category
    /// [`IMPORTED_CATEGORY`]. Files named like a built-in formula (or one of its Mandelbulb3D
    /// aliases) are skipped: the built-in translation stays.
    pub fn load_m3f_files(&mut self, paths: &[std::path::PathBuf]) -> M3fImport {
        let mut out = M3fImport::default();
        for p in paths {
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            if self.find_alias(&stem).is_some_and(|f| f.builtin) {
                out.builtin.push(stem);
                continue;
            }
            let defs = m3f::translate_file(p).and_then(|t| lang::parse_library_texts(&m3f::with_category(&t.source, IMPORTED_CATEGORY)).map_err(|e| e.to_string()));
            match defs {
                Ok(defs) => {
                    let name = defs.first().map_or(stem, |(d, _)| d.name.clone());
                    defs.into_iter().for_each(|(d, t)| self.add(d, &p.display().to_string(), t, false));
                    out.added.push((p.clone(), name));
                }
                Err(e) => out.failed.push((p.clone(), e)),
            }
        }
        out
    }

    /// Adds (or replaces) the formulas of a source text; returns their names.
    pub fn add_source(&mut self, src: &str, origin: &str) -> Result<Vec<String>, LangError> {
        let defs = lang::parse_library_texts(src)?;
        let names = defs.iter().map(|(d, _)| d.name.clone()).collect();
        defs.into_iter().for_each(|(d, t)| self.add(d, origin, t, false));
        Ok(names)
    }

    pub fn get(&self, name: &str) -> Option<Arc<Formula>> {
        self.by_name.get(name).map(|i| self.formulas[*i].clone())
    }

    /// Looks up by name or alias, ignoring case.
    pub fn find(&self, name: &str) -> Option<Arc<Formula>> {
        self.get(name).or_else(|| self.by_alias.get(&name.trim().to_lowercase()).map(|i| self.formulas[*i].clone()))
    }

    /// Looks up by alias first (importers: MB3D names), then by name.
    pub fn find_alias(&self, name: &str) -> Option<Arc<Formula>> {
        self.by_alias.get(&name.trim().to_lowercase()).map(|i| self.formulas[*i].clone()).or_else(|| self.get(name))
    }

    pub fn all(&self) -> &[Arc<Formula>] {
        &self.formulas
    }

    /// Categories in first-seen order.
    pub fn categories(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for f in &self.formulas {
            if !out.contains(&f.def.category) {
                out.push(f.def.category.clone());
            }
        }
        out
    }
}

/// The global library as a snapshot: readers take the current one (no lock is held while they
/// use it, so nested lookups never wait for a writer); writers build a changed copy and swap
/// it in, one at a time (`WRITER`).
static LIBRARY: LazyLock<RwLock<Arc<Library>>> = LazyLock::new(|| RwLock::new(Arc::new(Library::builtin())));
static WRITER: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The current formula library.
pub fn library() -> Arc<Library> {
    LIBRARY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Changes the global library: `f` works on a copy that then replaces it.
fn change<T>(f: impl FnOnce(&mut Library) -> T) -> T {
    let _w = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    let mut lib = (*library()).clone();
    let out = f(&mut lib);
    *LIBRARY.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(lib);
    out
}

/// Adds the user formulas of `dir` to the global library.
pub fn load_user_formulas(dir: &std::path::Path) {
    change(|lib| lib.load_dir(dir));
}

/// Category of the Mandelbulb3D formulas the user imported.
pub const IMPORTED_CATEGORY: &str = "Imported";

/// What an import of Mandelbulb3D formula files did.
#[derive(Debug, Default)]
pub struct M3fImport {
    /// Files that translated, with the name of the formula they added.
    pub added: Vec<(std::path::PathBuf, String)>,
    /// Names of files that were skipped because a built-in formula has that name.
    pub builtin: Vec<String>,
    /// Files that could not be translated or copied, with the reason.
    pub failed: Vec<(std::path::PathBuf, String)>,
}

/// The Mandelbulb3D formula files (`*.m3f`, any case) directly in `dir`, sorted.
pub fn m3f_files_in(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("m3f"))).collect();
    paths.sort();
    paths
}

/// Imports Mandelbulb3D formula files: those that translate are added to the library in the
/// category [`IMPORTED_CATEGORY`] and copied into `keep` (the user formula folder), so they are
/// loaded again at every start.
pub fn import_m3f(paths: &[std::path::PathBuf], keep: &std::path::Path) -> M3fImport {
    let mut out = change(|lib| lib.load_m3f_files(paths));
    if out.added.is_empty() {
        return out;
    }
    if let Err(e) = std::fs::create_dir_all(keep) {
        let reason = format!("cannot create {}: {e}", keep.display());
        out.failed.extend(out.added.drain(..).map(|(p, _)| (p, reason.clone())));
        return out;
    }
    let mut kept = Vec::new();
    for (p, name) in std::mem::take(&mut out.added) {
        let Some(file) = p.file_name() else { continue };
        let dest = keep.join(file);
        let same = std::fs::canonicalize(&p).ok().is_some_and(|a| std::fs::canonicalize(&dest).ok() == Some(a));
        match if same { Ok(0) } else { std::fs::copy(&p, &dest) } {
            Ok(_) => kept.push((p, name)),
            Err(e) => out.failed.push((p, format!("cannot copy to {}: {e}", dest.display()))),
        }
    }
    out.added = kept;
    out
}

/// Looks a formula up in the global library (name or alias).
pub fn find(name: &str) -> Option<Arc<Formula>> {
    library().find(name)
}

/// Adds (or replaces) the formulas of a source text in the global library (formula editor,
/// formulas stored in scenes); returns their names.
pub fn add_source(src: &str, origin: &str) -> Result<Vec<String>, LangError> {
    change(|lib| lib.add_source(src, origin))
}

/// The source texts of the formulas `names` uses that do not come with the program (user
/// files, edited or imported formulas), by formula name: a scene carries them along.
pub fn user_sources<'a>(names: impl Iterator<Item = &'a str>) -> std::collections::BTreeMap<String, String> {
    let lib = library();
    names.filter_map(|n| lib.find(n)).filter(|f| !f.builtin).map(|f| (f.def.name.clone(), f.text.clone())).collect()
}

/// Registers formula sources a scene carried along, unless the library has the same text
/// already. Problems go to the library's error list.
pub fn register_sources(sources: &std::collections::BTreeMap<String, String>) {
    let current = library();
    if sources.iter().all(|(name, text)| current.get(name).is_some_and(|f| f.text == *text)) {
        return;
    }
    change(|lib| register_into(lib, sources));
}

fn register_into(lib: &mut Library, sources: &std::collections::BTreeMap<String, String>) {
    for (name, text) in sources {
        if lib.get(name).is_some_and(|f| f.text == *text) {
            continue;
        }
        if let Err(e) = lib.add_source(text, "scene") {
            lib.errors.push(format!("formula \"{name}\" from a scene: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_formulas_travel_with_scenes_and_change_the_shader() {
        let src = |k: f64| format!("formula \"Test Embedded\" {{\n    param s \"Scale\" = 2\n    iter {{\n        x = x * s + cx * {k}\n        y = y * s + cy\n        z = z * s + cz\n        dr = dr * s\n    }}\n}}\n");
        add_source(&src(1.0), "editor").expect("parses");
        let mut scene = crate::Scene::default();
        scene.fractal.slots = vec![crate::scene::Slot::new("Test Embedded"), crate::scene::Slot::new("Mandelbulb")];
        let json = scene.to_json();
        let back: crate::Scene = serde_json::from_str(&json).expect("json");
        assert_eq!(back.formulas.len(), 1, "only the non-built-in formula");
        assert!(back.formulas["Test Embedded"].contains("cx * 1"));
        let sig1 = crate::Program::for_scene(&scene).signature();
        // A scene with a changed version registers it; the shader signature follows the text.
        let changed = json.replace("cx * 1", "cx * 3");
        let loaded = crate::Scene::from_json(&changed).expect("load");
        assert!(loaded.formulas.is_empty(), "registered and emptied");
        assert!(find("Test Embedded").is_some_and(|f| f.text.contains("cx * 3")));
        assert_ne!(sig1, crate::Program::for_scene(&scene).signature());
    }

    #[test]
    fn imported_m3f_formulas_get_their_own_category_and_are_kept() {
        let base = std::env::temp_dir().join(format!("rmb-m3f-import-{}", std::process::id()));
        let (src, keep) = (base.join("src"), base.join("keep"));
        std::fs::create_dir_all(&src).expect("temp dir");
        let jit = "[OPTIONS]\n.DEScale = 1\n.SIPow = 2\n.Version = 9\n.Double Scale = 2\n[SOURCE]\nprocedure TestScale(var x, y, z, w: Double; PIteration3D: TPIteration3D);\nbegin\n  x := x * Scale;\n  y := y * Scale;\n  z := z * Scale;\nend;\n[END]\n\nTest formula\n";
        std::fs::write(src.join("TestImportScale.M3F"), jit).expect("write");
        // A file named like a built-in Mandelbulb3D formula is skipped; garbage fails.
        let builtin = library().all().iter().find(|f| f.builtin && f.def.category.starts_with("MB3D")).and_then(|f| f.def.aliases.first().map(|a| a.name.clone())).expect("a built-in MB3D formula");
        std::fs::write(src.join(format!("{builtin}.m3f")), jit).expect("write");
        std::fs::write(src.join("Broken.m3f"), "not a formula").expect("write");
        std::fs::write(src.join("notes.txt"), "ignored").expect("write");

        let files = m3f_files_in(&src);
        assert_eq!(files.len(), 3, "only .m3f files, any case");
        let r = import_m3f(&files, &keep);
        assert_eq!(r.added.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), ["TestImportScale"]);
        assert_eq!(r.builtin, [builtin]);
        assert_eq!(r.failed.len(), 1);
        let f = find("TestImportScale").expect("added");
        assert_eq!(f.def.category, IMPORTED_CATEGORY);
        assert!(!f.builtin && f.text.contains(&format!("category \"{IMPORTED_CATEGORY}\"")));
        assert!(keep.join("TestImportScale.M3F").is_file(), "kept for the next start");
        assert!(!keep.join("Broken.m3f").exists());

        // At start the formula folder is read again; importing from it does not copy onto itself.
        let mut lib = Library::builtin();
        lib.load_dir(&keep);
        assert!(lib.get("TestImportScale").is_some_and(|f| f.def.category == IMPORTED_CATEGORY));
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
        assert_eq!(import_m3f(&m3f_files_in(&keep), &keep).added.len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn builtin_formula_names_are_unique() {
        // A later file's formula of the same name replaces the earlier one without notice.
        let mut seen = std::collections::HashSet::new();
        for (file, src) in BUILTIN {
            for (d, _) in lang::parse_library_texts(src).expect("parses") {
                assert!(seen.insert(d.name.clone()), "{file}: formula '{}' is defined twice", d.name);
            }
        }
    }

    #[test]
    fn formula_hints_apply_when_chosen() {
        let mut s = crate::Scene::default();
        s.fractal.slots = vec![crate::scene::Slot::new("Kali box")];
        let done = s.main_formula_chosen(0, "Mandelbulb");
        assert_eq!(s.fractal.bailout, 16.0);
        assert!(s.fractal.julia && s.fractal.julia_c[..3] == [-0.68, -1.83, -1.07]);
        assert_eq!(s.fractal.max_iterations, 20);
        assert_eq!(done.len(), 4, "{done:?}");
        // Back to a formula without hints: the defaults return.
        s.fractal.slots[0].formula = "Mandelbulb".into();
        s.main_formula_chosen(0, "Kali box");
        let d = crate::scene::Fractal::default();
        assert!(!s.fractal.julia);
        assert_eq!((s.fractal.bailout, s.fractal.max_iterations), (d.bailout, d.max_iterations));
        // In a hybrid the bailout is only raised; Julia and iterations stay.
        s.fractal.slots.push(crate::scene::Slot::new("Amazing Box"));
        s.fractal.bailout = 100.0;
        assert!(s.fractal.formula_chosen(1, "Mandelbulb").is_empty());
        s.fractal.bailout = 4.0;
        assert_eq!(s.fractal.formula_chosen(1, "Mandelbulb"), vec!["bailout 16".to_string()]);
        assert!(!s.fractal.julia);
    }

    #[test]
    fn builtin_library_parses() {
        let lib = library();
        assert!(lib.errors.is_empty(), "{:?}", lib.errors);
        assert!(lib.all().len() >= 20, "only {} formulas", lib.all().len());
        assert!(lib.find("integer power").is_some());
        // Every built-in formula knows its own text, which parses back to the same formula.
        for f in lib.all() {
            let back = lang::parse_library(&f.text).unwrap_or_else(|e| panic!("{}: {e}", f.def.name));
            assert_eq!(back.len(), 1, "{}", f.def.name);
            assert_eq!(back[0].name, f.def.name);
        }
    }
}
