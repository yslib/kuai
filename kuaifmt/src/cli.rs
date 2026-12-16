use clap::Parser;
use kuaifmt::{FormatError, FormatOptions, format_source};
use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use walkdir::WalkDir;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(
    name = "kuaifmt",
    version,
    about = "Format Kuai source files or standard input"
)]
pub(crate) struct Args {
    /// A source file, directory (recursive .ku files), or '-' for stdin.
    #[arg(default_value = "-", value_name = "PATH")]
    paths: Vec<PathBuf>,

    /// Report unformatted files without modifying them (exit status 1).
    #[arg(long, conflicts_with = "stdout")]
    check: bool,

    /// Print the result instead of writing a file; requires one input.
    #[arg(long)]
    stdout: bool,

    /// Target line width.
    #[arg(long, default_value_t = 100)]
    width: usize,

    /// Number of spaces per indentation level.
    #[arg(long, default_value_t = 4)]
    indent_width: usize,
}

struct FormattedFile {
    path: PathBuf,
    original: String,
    formatted: String,
}

impl FormattedFile {
    fn changed(&self) -> bool {
        self.original != self.formatted
    }

    fn replace(&self) -> Result<()> {
        // Avoid truncating a source file on error, and do not modify an editor's
        // newly saved contents if the file changed while formatting.
        let parent = self.path.parent().ok_or("source file has no parent")?;
        let permissions = fs::metadata(&self.path)?.permissions();
        let mut temporary = NamedTempFile::new_in(parent)?;
        temporary.write_all(self.formatted.as_bytes())?;
        temporary.flush()?;
        temporary.as_file().set_permissions(permissions)?;
        if fs::symlink_metadata(&self.path)?.file_type().is_symlink()
            || fs::read_to_string(&self.path)? != self.original
        {
            return Err(format!("{} changed while formatting", self.path.display()).into());
        }
        temporary.persist(&self.path)?;
        Ok(())
    }
}

fn collect_files(paths: &[PathBuf]) -> Result<BTreeSet<PathBuf>> {
    let mut files = BTreeSet::new();
    for path in paths {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() {
            return Err(format!("refusing to format symbolic link {}", path.display()).into());
        }
        if metadata.is_file() {
            files.insert(fs::canonicalize(path)?);
        } else if metadata.is_dir() {
            for entry in WalkDir::new(path)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| {
                    entry.depth() == 0
                        || !entry.file_type().is_dir()
                        || (entry.file_name() != "target"
                            && !entry.file_name().to_string_lossy().starts_with('.'))
                })
            {
                let entry = entry?;
                if entry.file_type().is_file()
                    && entry.path().extension().is_some_and(|ext| ext == "ku")
                {
                    files.insert(fs::canonicalize(entry.path())?);
                }
            }
        } else {
            return Err(format!("not a regular file or directory: {}", path.display()).into());
        }
    }
    Ok(files)
}

fn format_input(source: &str, path: &Path, options: FormatOptions) -> Result<String> {
    match format_source(source, options) {
        Ok(output) => Ok(output),
        Err(FormatError::Syntax(errors)) => {
            // Diagnostics are byte-based. Editors need one-based lines and
            // character columns, including when comments contain Unicode.
            let mut starts = vec![0];
            starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
            let messages = errors
                .iter()
                .map(|error| {
                    let offset = error.span.start;
                    let line = starts.partition_point(|&start| start <= offset);
                    let column = source[starts[line - 1]..offset].chars().count() + 1;
                    format!("{}:{line}:{column}: {}", path.display(), error.message)
                })
                .collect::<Vec<_>>();
            Err(messages.join("\n").into())
        }
        Err(error) => Err(format!("{}: {error}", path.display()).into()),
    }
}

fn prepare(path: PathBuf, options: FormatOptions) -> Result<FormattedFile> {
    let original =
        fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let formatted = format_input(&original, &path, options)?;
    Ok(FormattedFile {
        path,
        original,
        formatted,
    })
}

/// True means success, false means check found formatting differences.
pub(crate) fn run(args: Args) -> Result<bool> {
    let options = FormatOptions {
        line_width: args.width,
        indent_width: args.indent_width,
    };
    let stdin = args.paths.iter().any(|path| path == Path::new("-"));
    if stdin {
        if args.paths.len() != 1 {
            return Err("stdin ('-') must be the only input".into());
        }
        let mut original = String::new();
        io::stdin().read_to_string(&mut original)?;
        let formatted = format_input(&original, Path::new("<stdin>"), options)?;
        if args.check {
            return Ok(original == formatted);
        }
        io::stdout().lock().write_all(formatted.as_bytes())?;
        return Ok(true);
    }

    let files = collect_files(&args.paths)?;
    if args.stdout && files.len() != 1 {
        return Err("--stdout requires exactly one source file".into());
    }
    // Validate every input before replacing any file. A syntax error anywhere
    // in the requested set must not leave a partially formatted batch.
    let prepared = files
        .into_iter()
        .map(|path| prepare(path, options))
        .collect::<Result<Vec<_>>>()?;

    if args.stdout {
        io::stdout()
            .lock()
            .write_all(prepared[0].formatted.as_bytes())?;
        return Ok(true);
    }

    let mut clean = true;
    for file in prepared.iter().filter(|file| file.changed()) {
        if args.check {
            println!("{}", file.path.display());
            clean = false;
        } else {
            file.replace()
                .map_err(|error| format!("{}: {error}", file.path.display()))?;
        }
    }
    Ok(clean)
}
