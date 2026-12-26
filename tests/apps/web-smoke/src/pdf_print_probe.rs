use super::CounterState;
use fission::prelude::*;

#[fission_reducer(PrintSamplePdf)]
fn print_sample_pdf(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    if state.print_pending {
        return;
    }
    state.print_pending = true;
    state.print_status = Some("Preparing the sample PDF…".into());

    let ok = ctx
        .effects
        .bind(PrintSamplePdfFinished, reduce!(print_sample_pdf_finished));
    let err = ctx
        .effects
        .bind(PrintSamplePdfFailed, reduce!(print_sample_pdf_failed));
    ctx.effects
        .print_pdf(PrintPdfRequest {
            pdf: FileWriteSource::Bytes(
                include_bytes!("../../mobile-smoke/fixtures/two-page-print.pdf").to_vec(),
            ),
            job_name: Some("Fission web print smoke".into()),
            ..Default::default()
        })
        .on_ok(ok)
        .on_err(err);
}

#[fission_reducer(PrintSamplePdfFinished)]
fn print_sample_pdf_finished(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    state.print_pending = false;
    state.print_status = Some(match ctx.input.capability_ok(PRINT_PDF) {
        Some(result) => match result.outcome {
            PrintOutcome::Presented => "Print presented".into(),
            PrintOutcome::Submitted => "Print submitted".into(),
            PrintOutcome::Cancelled => "Print cancelled".into(),
        },
        None => "Print finished without a result".into(),
    });
}

#[fission_reducer(PrintSamplePdfFailed)]
fn print_sample_pdf_failed(state: &mut CounterState, ctx: &mut ReducerContext<CounterState>) {
    state.print_pending = false;
    state.print_status = Some(
        ctx.input
            .capability_error(PRINT_PDF)
            .map(|error| format!("Print failed: {}", error.message))
            .unwrap_or_else(|| "Print failed without an error result".into()),
    );
}

fission_component! {
    /// Exercises the browser print capability with real PDF bytes. The browser
    /// test intercepts only the final native dialog so the popup/load contract can
    /// be checked without requiring a human to dismiss Chrome UI.
    pub PdfPrintProbe<CounterState>
    view(_probe, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let status = state
            .print_status
            .clone()
            .unwrap_or_else(|| "Ready to print a two-page PDF".into());
    } => Column(
        gap: tokens.spacing.xs,
        children: [
            Button(
                child: Text("Print sample PDF"),
                key: "print-pdf",
                disabled: state.print_pending,
                on_press: with_reducer!(cx.build, PrintSamplePdf, print_sample_pdf),
            )
                .semantics_identifier("web-smoke.print-pdf"),
            Text(status).semantics_identifier("web-smoke.print-status"),
        ],
    )
}
