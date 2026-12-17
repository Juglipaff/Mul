use super::*;
use std::fs;
use std::process::{Command, Output};
use tempfile::{TempDir, tempdir};

const ENTRY: &str = "project/src/main.mul";
const OUT: &str = "out.bin";
const ROOT: &[&str] = &["--import-root", "project"];
const LIB: &str = "export fn answer()->uint{return 37;}";
const PRIVATE: &str = "SYNTHETIC_OUTSIDE_CONTENT";
const BOUNDARY: &[&str] = &["outside", "root", "denied", "restricted", "escape"];
const LIMIT: &[&str] = &["limit", "budget", "too large", "too many"];

struct Project(TempDir);

impl Project {
    fn new(source: &str) -> Self {
        let dir = Self(tempdir().unwrap());
        dir.write(ENTRY, source);
        dir
    }

    fn write(&self, path: &str, data: impl AsRef<[u8]>) {
        let target = self.0.path().join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, data).unwrap();
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        match fs::read(self.0.path().join(path)) {
            Ok(data) => Some(data),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("reading {path}: {e}"),
        }
    }

    #[cfg(unix)]
    fn link(&self, target: &str, name: &str) {
        std::os::unix::fs::symlink(target, self.0.path().join(name)).unwrap();
    }

    fn run(&self, flags: &[&str]) -> Output {
        let result = Command::new(env!("CARGO_BIN_EXE_mulc"))
            .current_dir(self.0.path())
            .args(flags)
            .args([ENTRY, OUT])
            .output()
            .expect("launch compiler");
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(result.stdout.is_empty(), "unexpected stdout");
        assert!(!err.contains(PRIVATE), "outside file contents in diagnostic");
        assert!(!err.contains("panicked at"), "{err}");
        assert!(matches!(result.status.code(), Some(0 | 1)), "{flags:?}: {result:?}");
        result
    }

    fn accepts(&self, flags: &[&str], answer: u128) {
        let result = self.run(flags);
        assert!(result.status.success(), "{result:?}");
        let binary = self.read(OUT).expect("missing compiler output");
        assert_eq!(execute(&binary, 0), Returned(word(answer)));
    }

    fn rejects(&self, flags: &[&str], reasons: &[&str]) {
        let before = self.read(OUT);
        let entry = self.read(ENTRY);
        let result = self.run(flags);
        assert_eq!(result.status.code(), Some(1), "{flags:?}: {result:?}");
        let diagnostic = String::from_utf8_lossy(&result.stderr).to_lowercase();
        let first = diagnostic.lines().next().unwrap_or_default();
        assert!(reasons.iter().any(|reason| first.contains(reason)), "{diagnostic}");
        assert_eq!(self.read(OUT), before, "failed compile changed output");
        assert_eq!(self.read(ENTRY), entry, "entry changed");
    }

    fn budget(&self, bytes: usize, files: usize, answer: u128) {
        let bytes = bytes.to_string();
        let files = files.to_string();
        self.accepts(&["--import-root", "project", "--max-source-bytes", &bytes,
            "--max-source-files", &files], answer);
    }

    fn over(&self, flag: &str, limit: usize) {
        self.rejects(&["--import-root", "project", flag, &limit.to_string()], LIMIT);
    }
}

fn importing(path: &str) -> String {
    format!("import dep from '{path}';halt dep.answer();")
}

mod trusted {
    use super::*;

    #[test]
    fn shared_module_above_entry_directory_is_allowed() {
        let p = Project::new(&importing("../../shared.mul"));
        p.write("shared.mul", LIB);
        p.accepts(&[], 37);
    }

    #[test]
    fn shared_abi_above_entry_directory_is_allowed() {
        let p = Project::new("import api from '../../api.json';halt 6;");
        p.write("api.json", "[]");
        p.accepts(&[], 6);
    }

    #[cfg(unix)]
    #[test]
    fn linked_shared_module_is_allowed() {
        let p = Project::new(&importing("shared.mul"));
        p.write("shared.mul", LIB);
        p.link("../../shared.mul", "project/src/shared.mul");
        p.accepts(&[], 37);
    }

    #[test]
    fn invalid_path_syntax_and_case_remain_errors() {
        let p = Project::new("halt;");
        p.write("project/src/lib.mul", LIB);
        p.write("project/src/lib.txt", LIB);
        p.write(OUT, b"old");
        let absolute = p.0.path().join("project/src/lib.mul");
        for path in [absolute.to_str().unwrap(), r".\lib.mul", "lib.txt", "LIB.mul"] {
            p.write(ENTRY, importing(path));
            p.rejects(&[], &["invalidimport", "missing import", "invalid import"]);
        }
    }

    #[test]
    fn working_directory_cannot_supply_a_missing_module() {
        let p = Project::new(&importing("lib.mul"));
        p.write("lib.mul", LIB);
        p.rejects(&[], &["missing import"]);
    }

    #[test]
    fn output_hard_link_to_transitive_input_is_preserved() {
        let p = linked_project();
        p.rejects(&[], &["alias"]);
        assert_alias(&p);
    }
}

fn linked_project() -> Project {
    let p = Project::new(&importing("mid.mul"));
    p.write("project/src/mid.mul",
        "import dep from '../lib.mul';export fn answer()->uint{return dep.answer();}");
    p.write("project/lib.mul", LIB);
    fs::hard_link(p.0.path().join("project/lib.mul"), p.0.path().join(OUT)).unwrap();
    p
}

fn assert_alias(p: &Project) {
    assert!(same_file::is_same_file(p.0.path().join(OUT), p.0.path().join("project/lib.mul")).unwrap());
    assert_eq!(p.read("project/lib.mul").unwrap(), LIB.as_bytes());
}

mod restricted {
    use super::*;

    #[test]
    fn shared_module_inside_root_and_explicit_output_outside_root_are_allowed() {
        let p = Project::new(&importing("../lib.mul"));
        p.write("project/lib.mul", LIB);
        p.write("lib.mul", "export fn answer()->uint{return 99;}");
        p.accepts(ROOT, 37);
    }

    #[test]
    fn absolute_root_and_relative_root_agree() {
        let p = Project::new(&importing("../lib.mul"));
        p.write("project/lib.mul", LIB);
        let root = p.0.path().join("project");
        p.accepts(&["--import-root", root.to_str().unwrap()], 37);
        p.accepts(ROOT, 37);
    }

    #[test]
    fn entry_must_belong_to_selected_root() {
        let p = Project::new("halt 1;");
        p.write("other/lib.mul", LIB);
        p.rejects(&["--import-root", "other"], BOUNDARY);
    }

    #[test]
    fn missing_root_never_falls_back_to_trusted_mode() {
        let p = Project::new("halt 1;");
        p.rejects(&["--import-root", "absent"], &["root", "absent"]);
    }

    #[test]
    fn sibling_with_common_name_prefix_is_outside() {
        let p = Project::new(&importing("../../project-copy/lib.mul"));
        p.write("project-copy/lib.mul", LIB);
        p.write(OUT, b"previous");
        p.rejects(ROOT, BOUNDARY);
    }

    #[test]
    fn unused_abi_import_still_requires_authorization() {
        let p = Project::new("import api from '../../api.json';halt 0;");
        p.write("api.json", "[]");
        p.rejects(ROOT, BOUNDARY);
    }

    #[test]
    fn indirect_import_is_checked_relative_to_importer() {
        let p = Project::new(&importing("../lib/mid.mul"));
        p.write("project/lib/mid.mul",
            "import dep from '../../shared.mul';export fn answer()->uint{return dep.answer();}");
        p.write("shared.mul", LIB);
        p.rejects(ROOT, BOUNDARY);
    }

    #[test]
    fn outside_text_never_appears_in_source_diagnostics() {
        let p = Project::new(&importing("../../hidden.mul"));
        p.write("hidden.mul", format!("@ {PRIVATE}"));
        p.write(OUT, b"previous");
        p.rejects(ROOT, BOUNDARY);
    }

    #[test]
    fn absolute_import_inside_root_still_violates_language_rules() {
        let p = Project::new("halt;");
        let path = p.0.path().join("project/lib.mul");
        p.write("project/lib.mul", LIB);
        p.write(ENTRY, importing(path.to_str().unwrap()));
        p.rejects(ROOT, &["invalidimport", "invalid import", "absolute"]);
    }

    #[test]
    fn normalized_duplicate_paths_share_nominal_types() {
        let p = Project::new("import a from '../lib.mul';import b from '../src/../lib.mul';
            a.Box x=b.Box(17);halt x.n;");
        p.write("project/lib.mul", "export struct Box {uint n;}");
        p.accepts(ROOT, 17);
    }

    #[test]
    fn output_alias_protection_survives_restricted_loading() {
        let p = linked_project();
        p.rejects(ROOT, &["alias"]);
        assert_alias(&p);
    }

    #[cfg(unix)]
    #[test]
    fn linked_module_inside_root_is_allowed() {
        let p = Project::new(&importing("alias.mul"));
        p.write("project/lib.mul", LIB);
        p.link("../lib.mul", "project/src/alias.mul");
        p.accepts(ROOT, 37);
    }

    #[cfg(unix)]
    #[test]
    fn linked_directory_outside_root_is_rejected() {
        let p = Project::new(&importing("lib/mod.mul"));
        p.write("shared/mod.mul", LIB);
        p.link("../../shared", "project/src/lib");
        p.rejects(ROOT, BOUNDARY);
    }

    #[cfg(unix)]
    #[test]
    fn linked_abi_outside_root_is_rejected() {
        let p = Project::new("import api from 'api.json';halt 4;");
        p.write("api.json", "[]");
        p.link("../../api.json", "project/src/api.json");
        p.rejects(ROOT, BOUNDARY);
    }

    #[cfg(unix)]
    #[test]
    fn chained_links_are_checked_at_final_destination() {
        let p = Project::new(&importing("alias.mul"));
        p.write("shared.mul", LIB);
        p.link("../../shared.mul", "project/src/mid.mul");
        p.link("mid.mul", "project/src/alias.mul");
        p.rejects(ROOT, BOUNDARY);
    }

    #[cfg(unix)]
    #[test]
    fn linked_entry_cannot_select_outside_source() {
        let p = Project(tempdir().unwrap());
        p.write("main.mul", "halt 1;");
        fs::create_dir_all(p.0.path().join("project/src")).unwrap();
        p.link("../../main.mul", ENTRY);
        p.rejects(ROOT, BOUNDARY);
    }

    #[cfg(unix)]
    #[test]
    fn output_symlink_to_abi_cannot_replace_input() {
        let p = Project::new("import api from 'api.json';halt 1;");
        p.write("project/src/api.json", "[]");
        p.link("project/src/api.json", OUT);
        p.rejects(ROOT, &["alias"]);
        assert!(p.0.path().join(OUT).is_symlink());
        assert_eq!(p.read("project/src/api.json").unwrap(), b"[]");
    }
}

mod budgets {
    use super::*;

    #[test]
    fn entry_bytes_include_bom_and_utf8() {
        let source = "\u{feff}// λ\nhalt 8;";
        let p = Project::new(source);
        p.budget(source.len(), 1, 8);
        p.over("--max-source-bytes", source.len() - 1);
    }

    #[test]
    fn unused_abi_bytes_count_toward_total() {
        let source = "import api from 'api.json';halt 9;";
        let abi = format!("[]{}", " ".repeat(4096));
        let p = Project::new(source);
        p.write("project/src/api.json", &abi);
        let bytes = source.len() + abi.len();
        p.budget(bytes, 2, 9);
        p.over("--max-source-bytes", bytes - 1);
        p.over("--max-source-files", 1);
    }

    #[test]
    fn diamond_counts_shared_input_once() {
        let source = "import a from 'a.mul';import b from 'b.mul';halt a.get()+b.get();";
        let left = "import lib from '../lib.mul';export fn get()->uint{return lib.answer();}";
        let right = "import lib from './../lib.mul';export fn get()->uint{return lib.answer();}";
        let p = Project::new(source);
        p.write("project/src/a.mul", left);
        p.write("project/src/b.mul", right);
        p.write("project/lib.mul", LIB);
        let bytes = source.len() + left.len() + right.len() + LIB.len();
        p.budget(bytes, 4, 74);
        p.over("--max-source-files", 3);
        p.over("--max-source-bytes", bytes - 1);
    }

    #[test]
    fn unrelated_files_do_not_consume_source_budget() {
        let source = "halt 2;";
        let p = Project::new(source);
        p.write("project/src/unused.mul", " ".repeat(8192));
        p.budget(source.len(), 1, 2);
    }

    #[test]
    fn oversized_dependency_fails_before_diagnostics_expose_content() {
        let p = Project::new(&importing("lib.mul"));
        p.write("project/src/lib.mul", format!("@ {PRIVATE}{}", " ".repeat(8192)));
        p.over("--max-source-bytes", 1024);
    }
}

mod properties {
    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig { cases: 16, failure_persistence: None, ..Default::default() })]

        #[test]
        fn trusted_relative_imports_preserve_selected_module(
            depth in 1usize..7, n in 0u16..10000
        ) {
            let prefix = "d/".repeat(depth);
            let p = Project::new(&importing(&format!("{prefix}mid.mul")));
            let path = format!("{}lib.mul", "../".repeat(depth + 1));
            p.write(&format!("project/src/{prefix}mid.mul"),
                format!("import lib from '{path}';export fn answer()->uint{{return lib.answer();}}"));
            p.write("project/lib.mul", format!("export fn answer()->uint{{return {n};}}"));
            p.accepts(&[], n.into());
        }

        #[test]
        fn normalized_paths_respect_component_boundaries(
            depth in 1usize..6, outside in any::<bool>(), dots in 0usize..4
        ) {
            let prefix = "d/".repeat(depth);
            let p = Project::new(&importing(&format!("{prefix}mid.mul")));
            let parents = depth + 1 + usize::from(outside);
            let path = format!("{}{}lib.mul", "./".repeat(dots), "../".repeat(parents));
            p.write(&format!("project/src/{prefix}mid.mul"),
                format!("import lib from '{path}';export fn answer()->uint{{return lib.answer();}}"));
            p.write("project/lib.mul", LIB);
            p.write("lib.mul", "export fn answer()->uint{return 98;}");
            if outside {
                p.rejects(ROOT, BOUNDARY);
            } else {
                p.accepts(ROOT, 37);
            }
        }

        #[test]
        fn repeated_normalized_imports_use_one_dependency_budget(
            count in 2usize..12, padding in 0usize..512
        ) {
            let mut source = String::new();
            for i in 0..count {
                source.push_str(&format!("import a{i} from '{}lib.mul';", "./".repeat(i)));
            }
            source.push_str(&format!("halt a0.answer()+a{}.answer();", count - 1));
            let lib = format!("{LIB}{}", " ".repeat(padding));
            let p = Project::new(&source);
            p.write("project/src/lib.mul", &lib);
            p.budget(source.len() + lib.len(), 2, 74);
        }

        #[test]
        fn byte_budget_tracks_raw_bytes_across_modules(
            prefix in 0usize..256, suffix in 0usize..256
        ) {
            let source = format!("// {}\n{}", "λ".repeat(prefix), importing("lib.mul"));
            let lib = format!("// {}\n{LIB}", "🦀".repeat(suffix));
            let p = Project::new(&source);
            p.write("project/src/lib.mul", &lib);
            let total = source.len() + lib.len();
            p.budget(total, 2, 37);
            p.over("--max-source-bytes", total - 1);
        }

        #[test]
        fn file_budget_bounds_breadth_independently_of_depth(count in 2usize..20) {
            let mut source = String::new();
            for i in 0..count {
                source.push_str(&format!("import m{i} from 'm{i}.mul';"));
            }
            source.push_str("halt m0.answer();");
            let p = Project::new(&source);
            for i in 0..count {
                p.write(&format!("project/src/m{i}.mul"), LIB);
            }
            p.budget(source.len() + count * LIB.len(), count + 1, 37);
            p.over("--max-source-files", count);
        }

        #[cfg(unix)]
        #[test]
        fn link_chain_policy_depends_on_destination(
            length in 1usize..7, outside in any::<bool>()
        ) {
            let p = Project::new(&importing("link0.mul"));
            p.write("project/lib.mul", LIB);
            p.write("shared.mul", LIB);
            for i in 0..length {
                let target = if i + 1 < length {
                    format!("link{}.mul", i + 1)
                } else if outside {
                    "../../shared.mul".to_owned()
                } else {
                    "../lib.mul".to_owned()
                };
                p.link(&target, &format!("project/src/link{i}.mul"));
            }
            if outside {
                p.rejects(ROOT, BOUNDARY);
            } else {
                p.accepts(ROOT, 37);
            }
        }
    }
}
