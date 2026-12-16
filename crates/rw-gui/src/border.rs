/// Fit nominal 3px dashes and 2px gaps for a 1px CSS border.
pub(crate) const DASH_LENGTH: f32 = 3.0;
const PREFERRED_GAP: f32 = 2.0;

/// Blink styled_stroke_data.cc:36-53. Closed contours have one gap per
/// dash, while open edges start and finish with a dash.
pub(crate) fn fit_dash_gap(length: f32, closed: bool) -> (usize, f32) {
    let end_gap = if closed { 0.0 } else { PREFERRED_GAP };
    let fewer = ((length + end_gap) / (DASH_LENGTH + PREFERRED_GAP)).floor();
    let more = fewer + 1.0;
    let end_dash = if closed { 0.0 } else { 1.0 };
    let gap = |count| (length - count * DASH_LENGTH) / (count - end_dash);
    let wider = gap(fewer);
    let narrower = gap(more);
    if narrower <= 0.0 || (wider - PREFERRED_GAP).abs() < (narrower - PREFERRED_GAP).abs() {
        (fewer as usize, wider)
    } else {
        (more as usize, narrower)
    }
}
