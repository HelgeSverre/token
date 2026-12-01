//! Time the phases of opening one text file, without a window.
//!
//! Mirrors what the editor does for a text document: load into a rope, build
//! the `Document`, then run the syntax worker's steps (snapshot, parse and
//! highlight, folds, outline). Prints wall time and resident memory after each
//! phase so large-file regressions are visible per phase.

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use clap::Parser;
use ropey::Rope;

use token::model::editor_area::DocumentId;
use token::syntax::LanguageId;

#[derive(Parser)]
#[command(about = "Profile the phases of opening a text file")]
struct Args {
    /// File to open.
    file: PathBuf,
    /// Only load the file; skip the syntax worker's phases.
    #[arg(long)]
    load_only: bool,
}

fn rss_mib() -> f64 {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    output
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| text.trim().parse::<f64>().ok())
        .map_or(0.0, |kib| kib / 1024.0)
}

struct Phases {
    started: Instant,
    last: Instant,
}

impl Phases {
    fn done(&mut self, name: &str, detail: &str) {
        let now = Instant::now();
        println!(
            "{name:<18} {:>10.1} ms   rss {:>9.1} MiB   {detail}",
            (now - self.last).as_secs_f64() * 1000.0,
            rss_mib(),
        );
        self.last = Instant::now();
    }
}

fn main() -> Result<()> {
    let args = Args::parse();
    let size = std::fs::metadata(&args.file)?.len();
    let language = LanguageId::from_path(&args.file);
    println!(
        "{} ({:.1} MiB, {language:?})",
        args.file.display(),
        size as f64 / (1024.0 * 1024.0)
    );

    let started = Instant::now();
    let mut phases = Phases {
        started,
        last: started,
    };

    let rope = Rope::from_reader(BufReader::new(File::open(&args.file)?))
        .with_context(|| format!("cannot read {}", args.file.display()))?;
    phases.done("load rope", &format!("{} lines", rope.len_lines()));

    let mut document = token::model::Document::with_text("");
    document.buffer = rope;
    document.language = language;
    phases.done("document", "");

    if !args.load_only && token::syntax::window::is_windowed(&document) {
        let mut parser = token::syntax::ParserState::new();
        let lines = document.buffer.len_lines();
        for top in [0, lines / 2, lines.saturating_sub(60)] {
            let plan = token::syntax::window::plan(&document.buffer, top..top + 60);
            let detail = format!(
                "lines {:?}, {} KiB",
                plan.window.lines,
                plan.bytes.len() / 1024
            );
            let text: Arc<str> = document.buffer.byte_slice(plan.bytes).to_string().into();
            let highlights = parser.highlight_fragment(text, language, plan.window.lines.start, 1);
            phases.done(
                "window",
                &format!("{detail}, {} lines highlighted", highlights.lines.len()),
            );
        }
    } else if !args.load_only {
        let source: Arc<str> = document.buffer.to_string().into();
        phases.done("snapshot", "");

        let mut parser = token::syntax::ParserState::new();
        let highlights =
            parser.parse_and_highlight_shared(Arc::clone(&source), language, DocumentId(1), 1);
        let tokens: usize = highlights.lines.values().map(|l| l.tokens.len()).sum();
        phases.done(
            "parse+highlight",
            &format!(
                "{} lines, {tokens} tokens (parse {:.0} ms, highlight {:.0} ms)",
                highlights.lines.len(),
                parser.last_timing().parse_ms.unwrap_or(0.0),
                parser.last_timing().highlight_ms.unwrap_or(0.0)
            ),
        );

        let tree = parser.syntax_tree_snapshot(DocumentId(1), 1);
        let folds = token::syntax::folding::detect(
            &document.buffer,
            token::folding::FoldStamp {
                revision: 1,
                language,
                policy_generation: 0,
            },
            document.text_settings.tabs,
            tree.as_ref(),
        );
        phases.done("folds", &format!("{} regions", folds.regions.len()));

        let outline = parser
            .get_cached_tree(DocumentId(1))
            .map(|(tree, lang)| token::outline::extract_outline(tree, &source, lang, 1));
        phases.done(
            "outline",
            &format!("{} roots", outline.map_or(0, |o| o.roots.len())),
        );
    }

    println!(
        "total              {:>10.1} ms",
        phases.started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}
