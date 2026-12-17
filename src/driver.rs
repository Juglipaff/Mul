use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, anyhow, ensure};
#[cfg(not(unix))]
use same_file::Handle;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

use crate::ast::{Item, Program};
use crate::lexer::{Span, lex_spanned};
use crate::{codegen, parser, sema};

fn diagnostic(file: &Path, source: &str, span: &Span, message: impl std::fmt::Display) -> anyhow::Error {
    let before = &source[..span.start];
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    let text = source[start..].split('\n').next().unwrap_or_default().trim_end_matches('\r');
    let indent: String = before[start..].chars().map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    let column = indent.len() + 1;
    let width = source[span.clone()].chars().take_while(|&c| c != '\n').count().max(1);
    anyhow!("{}:{line}:{column}: {message}\n{text}\n{indent}{}", file.display(), "^".repeat(width))
}

fn parse(file: &Path, source: &str) -> Result<Program> {
    let tokens = lex_spanned(source).map_err(|span| {
        diagnostic(file, source, &span, format!("unexpected token {:?}", &source[span.clone()]))
    })?;
    parser::parse(&tokens, source.len()).map_err(|e| diagnostic(file, source, &e.span, &e))
}

fn emit(entry: &Path, source: &str, program: &Program, files: &BTreeMap<String, String>) -> Result<Vec<u8>> {
    let name = entry.file_name().and_then(|s| s.to_str()).context("invalid entry file name")?;
    let analysis = sema::analyze(program, name, files).map_err(|e| {
        let text = files.get(&e.file).map_or(source, String::as_str);
        let path = entry.with_file_name(&e.file);
        diagnostic(&path, text, &e.span, format!("{:?}: {}", e.kind, e.message))
    })?;
    codegen::generate_typed(&analysis)
        .with_context(|| format!("failed to generate bytecode for {}", entry.display()))
}

pub fn compile(source: &str) -> Result<Vec<u8>> {
    let entry = Path::new("main.mul");
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let program = parse(entry, source)?;
    emit(entry, source, &program, &BTreeMap::new())
}

#[derive(Default)]
pub struct SourcePolicy {
    pub import_root: Option<PathBuf>,
    pub max_source_bytes: Option<u64>,
    pub max_source_files: Option<usize>,
}

struct ImportRoot {
    path: PathBuf,
    #[cfg(unix)]
    directory: File,
}

impl ImportRoot {
    fn new(path: &Path) -> Result<Self> {
        let path = fs::canonicalize(path)
            .with_context(|| format!("invalid import root {}", path.display()))?;
        ensure!(path.is_dir(), "import root must be a directory");
        #[cfg(unix)]
        let directory = {
            use rustix::fs::{Mode, OFlags, open};
            let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            File::from(open(&path, flags, Mode::empty()).context("cannot open import root")?)
        };
        Ok(Self {
            path,
            #[cfg(unix)]
            directory,
        })
    }

    fn resolve(&self, path: &Path) -> Result<PathBuf> {
        let target = fs::canonicalize(path)
            .with_context(|| format!("cannot resolve restricted source {}", path.display()))?;
        ensure!(target.starts_with(&self.path), "source outside import root: {}", path.display());
        Ok(target)
    }

    #[cfg(unix)]
    fn open(&self, path: &Path) -> Result<File> {
        use rustix::fs::{Mode, OFlags, openat};
        let target = self.resolve(path)?;
        let mut parts = target.strip_prefix(&self.path)?.iter().peekable();
        let mut file = self.directory.try_clone()?;
        while let Some(part) = parts.next() {
            let mut flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
            if parts.peek().is_some() {
                flags |= OFlags::DIRECTORY;
            }
            file = File::from(openat(&file, part, flags, Mode::empty())
                .with_context(|| format!("cannot open restricted source {}", path.display()))?);
        }
        Ok(file)
    }

    #[cfg(not(unix))]
    fn open(&self, path: &Path) -> Result<File> {
        Ok(File::open(self.resolve(path)?)?)
    }
}

fn has_entry(root: Option<&ImportRoot>, dir: &Path, part: &std::ffi::OsStr) -> Result<bool> {
    #[cfg(unix)]
    if let Some(root) = root {
        use std::os::unix::ffi::OsStrExt;
        let mut entries = rustix::fs::Dir::read_from(root.open(dir)?)?;
        return Ok(entries.any(|e| e.is_ok_and(|e| e.file_name().to_bytes() == part.as_bytes())));
    }
    #[cfg(not(unix))]
    let resolved = root.map(|root| root.resolve(dir)).transpose()?;
    #[cfg(not(unix))]
    let dir = resolved.as_deref().unwrap_or(dir);
    Ok(fs::read_dir(dir)?.any(|e| e.is_ok_and(|e| e.file_name() == part)))
}

fn import_path(root: &Path, name: &str, allowed: Option<&ImportRoot>) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    for component in Path::new(name).components() {
        match component {
            Component::ParentDir => path.push(".."),
            Component::Normal(part) => {
                let dir = if path.as_os_str().is_empty() { Path::new(".") } else { &path };
                ensure!(has_entry(allowed, dir, part)?, "missing import {name}");
                path.push(part);
            }
            _ => anyhow::bail!("invalid import {name}"),
        }
    }
    Ok(path)
}

struct Inputs {
    root: Option<ImportRoot>,
    bytes_left: u64,
    max_files: usize,
    paths: Vec<(PathBuf, fs::Metadata)>,
    files: BTreeMap<String, String>,
}

impl Inputs {
    fn read(&mut self, path: &Path) -> Result<String> {
        ensure!(self.paths.len() < self.max_files, "source file limit exceeded at {}", path.display());
        let file = match &self.root {
            Some(root) => root.open(path)?,
            None => File::open(path).with_context(|| format!("failed to open {}", path.display()))?,
        };
        let meta = file.metadata()?;
        if self.root.is_some() {
            ensure!(meta.is_file(), "restricted source must be a regular file: {}", path.display());
        }
        let mut data = Vec::new();
        file.take(self.bytes_left.saturating_add(1)).read_to_end(&mut data)
            .with_context(|| format!("failed to read {}", path.display()))?;
        self.bytes_left = self.bytes_left.checked_sub(data.len() as u64)
            .with_context(|| format!("source byte limit exceeded at {}", path.display()))?;
        let mut text = String::from_utf8(data)
            .with_context(|| format!("failed to read {} as UTF-8", path.display()))?;
        if text.starts_with('\u{feff}') {
            text.remove(0);
        }
        self.paths.push((path.to_path_buf(), meta));
        Ok(text)
    }

    fn load(&mut self, root: &Path, entry: &str, file: &str, source: &str, program: &Program, depth: usize) -> Result<()> {
        for item in &program.items {
            let Item::Import { path, .. } = &item.value else { continue };
            let Some(key) = sema::relative(file, path) else { continue };
            if key == entry || self.files.contains_key(&key) {
                continue;
            }
            if depth >= sema::MAX_IMPORT_DEPTH && key.ends_with(".mul") {
                return Err(diagnostic(&root.join(file), source, &item.span, "import depth limit exceeded"));
            }
            let (path, text) = import_path(root, &key, self.root.as_ref()).and_then(|path| {
                self.read(&path).map(|text| (path, text))
            }).map_err(|e| diagnostic(&root.join(file), source, &item.span, format!("import {key}: {e:#}")))?;
            if key.ends_with(".mul") {
                let child = parse(&path, &text)?;
                self.files.insert(key.clone(), String::new());
                self.load(root, entry, &key, &text, &child, depth + 1)?;
            }
            self.files.insert(key, text);
        }
        Ok(())
    }

    fn write(&self, output: &Path, bytecode: &[u8]) -> Result<()> {
        let target = if output.is_symlink() {
            fs::canonicalize(output).with_context(|| format!("failed to resolve {}", output.display()))?
        } else {
            output.to_owned()
        };
        let permissions = match fs::metadata(&target) {
            Ok(meta) => {
                ensure!(meta.is_file(), "invalid output {}", output.display());
                let file = OpenOptions::new().write(true).open(&target)
                    .with_context(|| format!("failed to open {}", output.display()))?;
                #[cfg(unix)]
                let target_meta = file.metadata()?;
                #[cfg(not(unix))]
                let handle = Handle::from_file(file)?;
                for (path, _input) in &self.paths {
                    #[cfg(unix)]
                    let alias = _input.dev() == target_meta.dev() && _input.ino() == target_meta.ino();
                    #[cfg(not(unix))]
                    let alias = Handle::from_path(path)? == handle;
                    ensure!(!alias, "output {} aliases input {}", output.display(), path.display());
                }
                Some(meta.permissions())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("failed to open {}", output.display())),
        };
        let parent = target.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let publish = || -> std::io::Result<()> {
            let mut staged = tempfile::NamedTempFile::new_in(parent)?;
            staged.write_all(bytecode)?;
            if let Some(mode) = permissions {
                staged.as_file().set_permissions(mode)?;
            }
            staged.persist(&target)?;
            Ok(())
        };
        publish().with_context(|| format!("failed to write {}", output.display()))
    }
}

pub fn compile_to_file(input: &Path, output: &Path) -> Result<()> {
    SourcePolicy::default().compile_to_file(input, output)
}

impl SourcePolicy {
    pub fn compile_to_file(&self, input: &Path, output: &Path) -> Result<()> {
        let root = self.import_root.as_deref().map(ImportRoot::new).transpose()?;
        let restricted = root.is_some();
        let mut inputs = Inputs {
            root,
            bytes_left: self.max_source_bytes.unwrap_or(if restricted { 16 * 1024 * 1024 } else { u64::MAX }),
            max_files: self.max_source_files.unwrap_or(if restricted { 1024 } else { usize::MAX }),
            paths: Vec::new(),
            files: BTreeMap::new(),
        };
        let source = inputs.read(input)?;
        let program = parse(input, &source)?;
        let base = input.parent().context("missing entry directory")?;
        let entry = input.file_name().and_then(|s| s.to_str()).context("invalid entry file name")?;
        inputs.load(base, entry, entry, &source, &program, 0)?;
        let code = emit(input, &source, &program, &inputs.files)?;
        inputs.write(output, &code)
    }
}
