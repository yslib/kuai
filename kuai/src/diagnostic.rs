//! Terminal presentation of driver diagnostics.

use kuai_session::Diagnostic;
use miette::{LabeledSpan, SourceSpan};
use thiserror::Error;

#[derive(Error, Debug, miette::Diagnostic)]
#[error("{message}")]
pub struct MietteDiagnostic {
    pub message: String,
    #[label(primary, "Here")]
    pub span: SourceSpan,
    #[label(collection)]
    pub related: Vec<LabeledSpan>,
    #[source_code]
    pub src: miette::NamedSource<String>,
}

pub fn render_as_miette(
    diagnostic: &Diagnostic,
    filename: String,
    source: String,
) -> MietteDiagnostic {
    MietteDiagnostic {
        message: diagnostic.message.clone(),
        span: SourceSpan::new(
            diagnostic.span.start.into(),
            diagnostic.span.end - diagnostic.span.start,
        ),
        related: diagnostic
            .related
            .iter()
            .map(|label| {
                LabeledSpan::new_with_span(Some(label.message.clone()), label.span.clone())
            })
            .collect(),
        src: miette::NamedSource::new(filename, source),
    }
}

pub fn report(diagnostic: &Diagnostic, source: &str) {
    let adapter = render_as_miette(diagnostic, "stdin".into(), source.to_owned());
    eprintln!("{:?}", miette::Report::new(adapter));
}
