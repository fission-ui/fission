use fission_ir::op::TextRun;
use std::ops::Range;

/// Slices monotonically increasing paragraph ranges without rescanning every
/// rich-text run for each paragraph.
pub(super) struct RichTextRunSlicer<'a> {
    runs: &'a [TextRun],
    run_index: usize,
    run_start: usize,
}

impl<'a> RichTextRunSlicer<'a> {
    pub(super) fn new(runs: &'a [TextRun]) -> Self {
        Self {
            runs,
            run_index: 0,
            run_start: 0,
        }
    }

    pub(super) fn slice(&mut self, range: Range<usize>, include_end: bool) -> Vec<TextRun> {
        let mut sliced = Vec::new();
        while let Some(run) = self.runs.get(self.run_index) {
            let run_start = self.run_start;
            let run_end = run_start + run.text.len();

            if run.text.is_empty() {
                if run_start < range.start {
                    self.advance();
                    continue;
                }
                if run_start > range.end {
                    break;
                }
                if run_start < range.end || (include_end && run_start == range.end) {
                    sliced.push(run.clone());
                }

                // Empty runs at a shared boundary belong to both adjacent
                // ranges under the previous slicing contract. Leave them for
                // the next call when a segment ends at their offset.
                if run_start == range.end {
                    break;
                }
                self.advance();
                continue;
            }

            if run_end <= range.start {
                self.advance();
                continue;
            }
            if run_start >= range.end {
                break;
            }

            let start = run_start.max(range.start);
            let end = run_end.min(range.end);
            if start < end {
                sliced.push(TextRun {
                    text: run.text[start - run_start..end - run_start].to_owned(),
                    style: run.style.clone(),
                });
            }

            if run_end <= range.end {
                self.advance();
            } else {
                break;
            }
        }
        sliced
    }

    fn advance(&mut self) {
        if let Some(run) = self.runs.get(self.run_index) {
            self.run_start += run.text.len();
            self.run_index += 1;
        }
    }
}
