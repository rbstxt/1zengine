use kurbo::{
    Affine, BezPath, Cap, Ellipse, Join, Line, ParamCurve, ParamCurveNearest, PathEl, PathSeg,
    Point, QuadBez, Rect, Shape, Stroke, StrokeOpts, Vec2,
};
use linesweeper::{FillRule, topology::Topology};

const COINCIDE_EPS: f64 = 1e-3;
const HANDLE_RATIO: f64 = 1.0 / 3.0;

pub(crate) fn rectangle(a: Point, b: Point) -> BezPath {
    Rect::from_points(a, b).to_path(0.1)
}

pub(crate) fn ellipse(a: Point, b: Point) -> BezPath {
    let mut path = Ellipse::from_rect(Rect::from_points(a, b)).to_path(0.1);
    ensure_closed(&mut path);
    path
}

fn ensure_closed(path: &mut BezPath) {
    if !path.is_empty() && !matches!(path.elements().last(), Some(PathEl::ClosePath)) {
        path.close_path();
    }
}

pub(crate) fn line(a: Point, b: Point) -> BezPath {
    BezPath::from_vec(vec![PathEl::MoveTo(a), PathEl::LineTo(b)])
}

/// Ramer-Douglas-Peucker simplification to prevent 3x-6x SVG bloat on vector brush strokes.
fn simplify_points(points: &[Point], epsilon: f64) -> Vec<Point> {
    if points.len() <= 2 || epsilon <= 0.0 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    let eps_sq = epsilon * epsilon;
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let a = points[start];
        let b = points[end];
        let ab = b - a;
        let len_sq = ab.hypot2();
        let mut max_dist_sq = 0.0;
        let mut max_idx = start;
        for (i, &p) in points.iter().enumerate().take(end).skip(start + 1) {
            let dist_sq = if len_sq < 1e-12 {
                (p - a).hypot2()
            } else {
                let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
                let proj = a + ab * t;
                (p - proj).hypot2()
            };
            if dist_sq > max_dist_sq {
                max_dist_sq = dist_sq;
                max_idx = i;
            }
        }
        if max_dist_sq > eps_sq {
            keep[max_idx] = true;
            stack.push((start, max_idx));
            stack.push((max_idx, end));
        }
    }
    points
        .iter()
        .enumerate()
        .filter_map(|(i, &p)| keep[i].then_some(p))
        .collect()
}

pub(crate) fn brush(points: &[Point], width: f64) -> BezPath {
    let Some(&first) = points.first() else {
        return BezPath::new();
    };
    if points.len() < 2 || points.iter().all(|point| point.distance(first) < 0.01) {
        let mut circle = kurbo::Circle::new(first, width / 2.0).to_path(0.1);
        ensure_closed(&mut circle);
        return circle;
    }
    let epsilon = (width * 0.04).clamp(0.4, 1.5);
    let simplified = simplify_points(points, epsilon);
    let pts = if simplified.len() >= 2 {
        &simplified[..]
    } else {
        points
    };
    let mut path = BezPath::new();
    path.move_to(pts[0]);
    if pts.len() == 2 {
        path.line_to(pts[1]);
    } else {
        // Interpolate adjacent samples so slow strokes and fast strokes have the same width.
        for pair in pts.windows(2).take(pts.len() - 2) {
            path.quad_to(pair[0], pair[0].midpoint(pair[1]));
        }
        let last = pts.len() - 1;
        path.quad_to(pts[last - 1], pts[last]);
    }
    let style = Stroke::new(width)
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    let outlined = kurbo::stroke(&path, &style, &StrokeOpts::default(), 0.25);
    // Resolve self-crossings into clean nonzero union contours (matches Paper.js blob union).
    resolve_nonzero_union(&outlined).unwrap_or(outlined)
}

fn resolve_nonzero_union(path: &BezPath) -> Option<BezPath> {
    let topology = Topology::from_path(&closed(path), 1e-4).ok()?;
    let mut combined = BezPath::new();
    for contour in topology
        .contours(|winding| FillRule::NonZero.is_inside(*winding))
        .into_contours()
    {
        if !contour.path.is_empty() {
            combined.extend(contour.path.elements().iter().copied());
        }
    }
    (!combined.is_empty()).then_some(combined)
}

/// Boolean union of two filled paths using exact Bezier topology.
pub(crate) fn union(a: &BezPath, b: &BezPath) -> Option<BezPath> {
    let topology = Topology::from_paths_binary(&closed(a), &closed(b), 1e-4).ok()?;
    let mut combined = BezPath::new();
    for contour in topology
        .contours(|winding| winding.shape_a != 0 || winding.shape_b != 0)
        .into_contours()
    {
        if !contour.path.is_empty() {
            combined.extend(contour.path.elements().iter().copied());
        }
    }
    (!combined.is_empty()).then_some(combined)
}

/// True if two filled paths overlap or touch geometrically.
pub(crate) fn paths_touch(a: &BezPath, b: &BezPath) -> bool {
    let ba = a.bounding_box();
    let bb = b.bounding_box();
    if ba.x1 < bb.x0 || ba.x0 > bb.x1 || ba.y1 < bb.y0 || ba.y0 > bb.y1 {
        return false;
    }
    if let Ok(topology) = Topology::from_paths_binary(&closed(a), &closed(b), 1e-4) {
        return !topology.is_disjoint(FillRule::NonZero);
    }
    false
}

pub(crate) fn stroke(path: &BezPath, width: f64) -> BezPath {
    let style = Stroke::new(width)
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    kurbo::stroke(path, &style, &StrokeOpts::default(), 0.1)
}

// SVG fills implicitly close each subpath, including open paths with a fill.
pub(crate) fn closed(path: &BezPath) -> BezPath {
    let mut result = BezPath::new();
    let mut open = false;
    for element in path.iter() {
        if matches!(element, PathEl::MoveTo(_)) && open {
            result.close_path();
        }
        result.push(element);
        open = !matches!(element, PathEl::ClosePath);
    }
    if open {
        result.close_path();
    }
    result
}

/// Winding contribution of a single implicit closing line, identical to the segment that
/// `closed()` inserts as `PathEl::ClosePath` (kurbo's `PathSeg::winding` semantics).
#[inline]
fn closing_line_winding(from: Point, to: Point, point: Point) -> i32 {
    // `Shape for [PathEl; N]` sums the exact `PathSeg::winding` contributions of the path.
    [PathEl::MoveTo(from), PathEl::LineTo(to)].winding(point)
}

pub(crate) fn contains_with_rule(path: &BezPath, point: Point, even_odd: bool) -> bool {
    // Zero-allocation equivalent of `closed(path).winding(point)`: the winding of the path's own
    // segments plus the winding of every implicit closing line that `closed()` would insert
    // (one per open subpath, right before the next `MoveTo` or at the end of the path).
    let mut w = path.winding(point);
    let mut start = Point::ORIGIN;
    let mut last = Point::ORIGIN;
    let mut open = false;
    for (index, &element) in path.elements().iter().enumerate() {
        if open && matches!(element, PathEl::MoveTo(_)) && last != start {
            w += closing_line_winding(last, start, point);
        }
        match element {
            PathEl::MoveTo(p) => {
                start = p;
                last = p;
            }
            PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                // `kurbo::segments` treats a (malformed) leading drawing element as the subpath start.
                if index == 0 {
                    start = p;
                }
                last = p;
            }
            PathEl::ClosePath => last = start,
        }
        open = !matches!(element, PathEl::ClosePath);
    }
    if open && last != start {
        w += closing_line_winding(last, start, point);
    }
    if even_odd { w.abs() % 2 == 1 } else { w != 0 }
}

pub(crate) fn split_subpaths(path: &BezPath) -> Vec<BezPath> {
    let mut subpaths = Vec::new();
    let mut current = BezPath::new();
    for el in path.iter() {
        if matches!(el, PathEl::MoveTo(_)) && !current.is_empty() {
            subpaths.push(std::mem::take(&mut current));
        }
        current.push(el);
    }
    if !current.is_empty() {
        subpaths.push(current);
    }
    subpaths
}

/// Slightly expand a closed subpath outward from its centroid to avoid AA seams when filling holes.
pub(crate) fn expand_subpath(path: &BezPath, amount: f64) -> BezPath {
    let bbox = path.bounding_box();
    let cx = bbox.center().x;
    let cy = bbox.center().y;
    let w = bbox.width();
    let h = bbox.height();
    if w < 1e-6 || h < 1e-6 {
        return path.clone();
    }
    let sx = (w + 2.0 * amount) / w;
    let sy = (h + 2.0 * amount) / h;
    let transform = kurbo::Affine::translate((cx, cy))
        * kurbo::Affine::scale_non_uniform(sx, sy)
        * kurbo::Affine::translate((-cx, -cy));
    let mut out = path.clone();
    out.apply_affine(transform);
    out
}

/// Check if any anchor of `path` lies inside `rect` OR any segment intersects the boundary of `rect`.
pub(crate) fn path_intersects_rect(path: &BezPath, rect: Rect) -> bool {
    let bbox = path.bounding_box();
    if bbox.x1 < rect.x0 || bbox.x0 > rect.x1 || bbox.y1 < rect.y0 || bbox.y0 > rect.y1 {
        return false;
    }
    for el in path.iter() {
        if let Some(p) = endpoint(el)
            && rect.contains(p)
        {
            return true;
        }
    }
    let corners = [
        Point::new(rect.x0, rect.y0),
        Point::new(rect.x1, rect.y0),
        Point::new(rect.x1, rect.y1),
        Point::new(rect.x0, rect.y1),
    ];
    let edges = [
        Line::new(corners[0], corners[1]),
        Line::new(corners[1], corners[2]),
        Line::new(corners[2], corners[3]),
        Line::new(corners[3], corners[0]),
    ];
    for seg in path.segments() {
        for edge in &edges {
            for hit in seg.intersect_line(*edge) {
                if (0.0..=1.0).contains(&hit.segment_t) && (0.0..=1.0).contains(&hit.line_t) {
                    return true;
                }
            }
        }
    }
    false
}

/// Split an open stroked path cleanly wherever `eraser` crosses its centerline,
/// preserving exact curve geometry and open stroke attributes.
pub(crate) fn split_open_path_by_polygon(path: &BezPath, eraser: &BezPath) -> Vec<BezPath> {
    let eraser_closed = closed(eraser);
    let mut eraser_edges = Vec::new();
    let mut start = Point::ORIGIN;
    let mut prev = Point::ORIGIN;
    kurbo::flatten(eraser_closed.iter(), 0.5, |el| match el {
        PathEl::MoveTo(p) => {
            start = p;
            prev = p;
        }
        PathEl::LineTo(p) => {
            if prev.distance(p) > 1e-6 {
                eraser_edges.push(Line::new(prev, p));
            }
            prev = p;
        }
        PathEl::ClosePath => {
            if prev.distance(start) > 1e-6 {
                eraser_edges.push(Line::new(prev, start));
            }
            prev = start;
        }
        _ => {}
    });

    let mut result: Vec<BezPath> = Vec::new();
    let mut current: Option<BezPath> = None;

    for seg in path.segments() {
        let mut ts = vec![0.0_f64, 1.0_f64];
        for edge in &eraser_edges {
            for hit in seg.intersect_line(*edge) {
                if hit.segment_t > 1e-5
                    && hit.segment_t < 1.0 - 1e-5
                    && hit.line_t >= -1e-5
                    && hit.line_t <= 1.0 + 1e-5
                {
                    ts.push(hit.segment_t);
                }
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

        for pair in ts.windows(2) {
            let (t0, t1) = (pair[0], pair[1]);
            if t1 - t0 < 1e-5 {
                continue;
            }
            let sub = seg.subsegment(t0..t1);
            let mid = sub.eval(0.5);
            if eraser_closed.winding(mid) != 0 {
                // Inside eraser: break current chain
                if let Some(chain) = current.take()
                    && chain.elements().len() >= 2
                {
                    result.push(chain);
                }
                continue;
            }
            let p0 = sub.start();
            let append_new = match &current {
                Some(chain) => chain
                    .elements()
                    .last()
                    .and_then(|&el| endpoint(el))
                    .is_none_or(|last| last.distance(p0) > 1e-2),
                None => true,
            };
            if append_new {
                if let Some(chain) = current.take()
                    && chain.elements().len() >= 2
                {
                    result.push(chain);
                }
                let mut chain = BezPath::new();
                chain.move_to(p0);
                current = Some(chain);
            }
            if let Some(chain) = &mut current {
                chain.push(seg_to_el(sub));
            }
        }
    }
    if let Some(chain) = current.take()
        && chain.elements().len() >= 2
    {
        result.push(chain);
    }
    result
}

fn seg_to_el(s: PathSeg) -> PathEl {
    match s {
        PathSeg::Line(l) => PathEl::LineTo(l.p1),
        PathSeg::Quad(q) => PathEl::QuadTo(q.p1, q.p2),
        PathSeg::Cubic(c) => PathEl::CurveTo(c.p1, c.p2, c.p3),
    }
}

/// Reverse an open single-subpath `BezPath` preserving exact curve geometry.
pub(crate) fn reverse_path(path: &BezPath) -> BezPath {
    let segs: Vec<PathSeg> = path.segments().collect();
    if segs.is_empty() {
        return path.clone();
    }
    let mut out = BezPath::new();
    out.move_to(segs[segs.len() - 1].end());
    for seg in segs.into_iter().rev() {
        match seg {
            PathSeg::Line(l) => out.line_to(l.p0),
            PathSeg::Quad(q) => out.quad_to(q.p1, q.p0),
            PathSeg::Cubic(c) => out.curve_to(c.p2, c.p1, c.p0),
        }
    }
    out
}

/// Append a straight line segment to the end of an open path (clearing outgoing handle on last vertex).
pub(crate) fn append_line_segment(path: &mut BezPath, end: Point) {
    path.line_to(end);
}

/// Close an open polyline path cleanly with `PathEl::ClosePath`.
pub(crate) fn close_line_path(path: &mut BezPath) {
    if !matches!(path.elements().last(), Some(PathEl::ClosePath)) {
        path.close_path();
    }
}

/// Join two open paths (`first`'s end connects straight to `second`'s start).
pub(crate) fn join_open_paths(first: &BezPath, second: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    for el in first.iter() {
        if !matches!(el, PathEl::ClosePath) {
            out.push(el);
        }
    }
    let first_end = out.elements().last().copied().and_then(endpoint);
    let mut second_iter = second.iter();
    if let Some(PathEl::MoveTo(p)) = second_iter.next()
        && first_end.is_none_or(|e| e.distance(p) > 1e-2)
    {
        out.line_to(p);
    }
    for el in second_iter {
        if !matches!(el, PathEl::ClosePath) {
            out.push(el);
        }
    }
    out
}

#[cfg(test)]
pub(crate) fn difference(path: &BezPath, eraser: &BezPath, even_odd: bool) -> BezPath {
    let mut combined = BezPath::new();
    for piece in difference_contours(path, eraser, even_odd) {
        combined.extend(piece.elements().iter().copied());
    }
    combined
}

/// Subtract `eraser` from `path` using exact Bezier topology and separate disconnected outer
/// contours (each paired with any holes it encloses), matching paper.js `separateCompoundPath`.
pub(crate) fn difference_contours(
    path: &BezPath,
    eraser: &BezPath,
    even_odd: bool,
) -> Vec<BezPath> {
    let rule = if even_odd {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    };
    let Ok(topology) = Topology::from_paths_binary(&closed(path), &closed(eraser), 1e-5) else {
        return vec![path.clone()];
    };
    // Keep untouched shapes intact, including their original SVG representation.
    if topology.is_disjoint(rule) {
        return vec![path.clone()];
    }
    let contours: Vec<BezPath> = topology
        .contours(|winding| rule.is_inside(winding.shape_a) && winding.shape_b == 0)
        .into_contours()
        .map(|contour| contour.path)
        .filter(|contour| !contour.is_empty())
        .collect();
    if contours.len() <= 1 {
        return contours;
    }
    separate_contours(contours)
}

fn separate_contours(contours: Vec<BezPath>) -> Vec<BezPath> {
    let mut outer = Vec::new();
    let mut holes = Vec::new();
    for contour in contours {
        let area = contour.area();
        if area.abs() < 1e-6 {
            continue;
        }
        if area > 0.0 {
            outer.push((area, contour));
        } else {
            holes.push((area.abs(), contour));
        }
    }
    if outer.is_empty() {
        return holes.into_iter().map(|(_, path)| path).collect();
    }
    // Sort smallest outer contour first so nested islands claim their own holes before larger ones.
    outer.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut remaining_holes = holes;
    let mut separated = Vec::with_capacity(outer.len());
    for (_, mut shape) in outer {
        let mut kept = Vec::new();
        for (hole_area, hole) in remaining_holes {
            let sample = hole.elements().iter().copied().find_map(endpoint);
            if sample.is_some_and(|point| shape.contains(point)) {
                shape.extend(hole.elements().iter().copied());
            } else {
                kept.push((hole_area, hole));
            }
        }
        remaining_holes = kept;
        separated.push(shape);
    }
    separated
}

pub(crate) fn endpoint(element: PathEl) -> Option<Point> {
    match element {
        PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
            Some(p)
        }
        PathEl::ClosePath => None,
    }
}

/// Returns `(start_moveto, last_seg_idx, is_closed)` for the subpath containing `index`.
fn subpath_range(elements: &[PathEl], index: usize) -> Option<(usize, usize, bool)> {
    if index >= elements.len() {
        return None;
    }
    let mut start = index;
    while start > 0 && !matches!(elements[start], PathEl::MoveTo(_)) {
        start -= 1;
    }
    if !matches!(elements[start], PathEl::MoveTo(_)) {
        return None;
    }
    let mut end = start + 1;
    while end < elements.len() && !matches!(elements[end], PathEl::MoveTo(_)) {
        end += 1;
    }
    // Elements of this subpath are `start..end`.
    let is_closed = end > start + 1 && matches!(elements[end - 1], PathEl::ClosePath);
    let last_seg = if is_closed {
        (end - 2).max(start)
    } else {
        end - 1
    };
    Some((start, last_seg, is_closed))
}

fn closing_segment_coincides(
    elements: &[PathEl],
    start: usize,
    last_seg: usize,
    is_closed: bool,
) -> bool {
    if !is_closed || last_seg <= start {
        return false;
    }
    match (endpoint(elements[start]), endpoint(elements[last_seg])) {
        (Some(a), Some(b)) => a.distance(b) < COINCIDE_EPS,
        _ => false,
    }
}

/// Returns unique editable anchors `(element_index, point)` deduplicating coinciding closing endpoints.
pub(crate) fn unique_anchors(path: &BezPath) -> Vec<(usize, Point)> {
    let elements = path.elements();
    let mut out = Vec::new();
    // Single forward pass: walk subpath by subpath (`start..end`, ending at the next `MoveTo`),
    // so the closure / coincidence test runs once per subpath instead of once per element.
    let mut start = 0;
    while start < elements.len() {
        let mut end = start + 1;
        while end < elements.len() && !matches!(elements[end], PathEl::MoveTo(_)) {
            end += 1;
        }
        // Everything before the first `MoveTo` has no subpath range: `subpath_range` returned `None`
        // for those elements, so the original loop emitted them without any dedup check.
        if matches!(elements[start], PathEl::MoveTo(_)) {
            let is_closed = end > start + 1 && matches!(elements[end - 1], PathEl::ClosePath);
            let last_seg = if is_closed {
                (end - 2).max(start)
            } else {
                end - 1
            };
            let coincides = closing_segment_coincides(elements, start, last_seg, is_closed);
            for (offset, element) in elements[start..end].iter().enumerate() {
                let Some(p) = endpoint(*element) else {
                    continue;
                };
                if start + offset == last_seg && coincides {
                    continue;
                }
                out.push((start + offset, p));
            }
        } else {
            // A leading drawing element before any `MoveTo`: `subpath_range` returns `None` for it,
            // so the original per-element loop emits every endpoint without a dedup check.
            for (offset, element) in elements[start..end].iter().enumerate() {
                if let Some(p) = endpoint(*element) {
                    out.push((start + offset, p));
                }
            }
        }
        start = end;
    }
    out
}

/// Apply one anchor move in place. Uses the current elements for the previous point, the subpath
/// range and the closure coincidence test, exactly like a single [`move_point`] call.
fn move_point_in_place(elements: &mut [PathEl], index: usize, point: Point) {
    let Some(previous) = elements.get(index).copied().and_then(endpoint) else {
        return;
    };
    let delta = point - previous;
    let range = subpath_range(elements, index);
    // The coincidence test must see the pre-move geometry (moving `start` would otherwise destroy it).
    let coincides = range.is_some_and(|(start, last_seg, is_closed)| {
        closing_segment_coincides(elements, start, last_seg, is_closed)
    });

    // Update target anchor itself
    elements[index] = match elements[index] {
        PathEl::MoveTo(_) => PathEl::MoveTo(point),
        PathEl::LineTo(_) => PathEl::LineTo(point),
        PathEl::QuadTo(c, _) => PathEl::QuadTo(c + delta, point),
        PathEl::CurveTo(a, b, _) => PathEl::CurveTo(a, b + delta, point),
        other => other,
    };

    if let Some((start, last_seg, _)) = range {
        // Update outgoing segment handle (if the next element is in the same subpath)
        if index < last_seg
            && let PathEl::CurveTo(a, b, end) = elements[index + 1]
        {
            elements[index + 1] = PathEl::CurveTo(a + delta, b, end);
        }
        // If moving anchor 0 (`start`) of a closed subpath whose closing segment coincides with `start`,
        // move that closing segment's endpoint and incoming handle together so closed shapes never rip!
        if index == start && coincides {
            elements[last_seg] = match elements[last_seg] {
                PathEl::CurveTo(a, b, _) => PathEl::CurveTo(a, b + delta, point),
                PathEl::QuadTo(c, _) => PathEl::QuadTo(c + delta, point),
                PathEl::LineTo(_) => PathEl::LineTo(point),
                other => other,
            };
        }
    }
}

/// Move a single anchor to `point` (its adjacent handles follow), returning a new path.
#[allow(dead_code)] // single-anchor entry point, exercised by the unit tests
pub(crate) fn move_point(path: &BezPath, index: usize, point: Point) -> BezPath {
    let mut next = path.elements().to_vec();
    move_point_in_place(&mut next, index, point);
    BezPath::from_vec(next)
}

/// Move multiple unique anchors together by `delta` without double-shifting shared segments.
pub(crate) fn move_points(path: &BezPath, indices: &[usize], delta: Vec2) -> BezPath {
    // One clone for the whole gesture: each anchor is moved in place on the shared buffer.
    let mut elements = path.elements().to_vec();
    let mut unique: Vec<usize> = indices.to_vec();
    unique.sort_unstable();
    unique.dedup();
    for idx in unique {
        if let Some(p) = elements.get(idx).copied().and_then(endpoint) {
            move_point_in_place(&mut elements, idx, p + delta);
        }
    }
    BezPath::from_vec(elements)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Control {
    index: usize,
    second: bool,
    pub point: Point,
}

pub(crate) fn control_handles(path: &BezPath, anchor: usize) -> [Option<Control>; 2] {
    let elements = path.elements();
    let range = subpath_range(elements, anchor);
    let incoming_index = match range {
        Some((start, last_seg, is_closed))
            if anchor == start
                && closing_segment_coincides(elements, start, last_seg, is_closed) =>
        {
            last_seg
        }
        _ => anchor,
    };
    let incoming = match elements.get(incoming_index) {
        Some(PathEl::CurveTo(_, point, end)) if point.distance(*end) > COINCIDE_EPS => {
            Some(Control {
                index: incoming_index,
                second: true,
                point: *point,
            })
        }
        Some(PathEl::QuadTo(point, end)) if point.distance(*end) > COINCIDE_EPS => Some(Control {
            index: incoming_index,
            second: false,
            point: *point,
        }),
        _ => None,
    };
    let anchor_pt = elements.get(anchor).copied().and_then(endpoint);
    let outgoing = range.and_then(|(_, last_seg, _)| {
        let next = anchor + 1;
        if next > last_seg {
            return None;
        }
        match elements.get(next) {
            Some(PathEl::CurveTo(point, _, _) | PathEl::QuadTo(point, _))
                if anchor_pt.is_none_or(|ap| point.distance(ap) > COINCIDE_EPS) =>
            {
                Some(Control {
                    index: next,
                    second: false,
                    point: *point,
                })
            }
            _ => None,
        }
    });
    [incoming, outgoing]
}

pub(crate) fn move_control(
    path: &BezPath,
    anchor: usize,
    control: Control,
    point: Point,
    break_collinear: bool,
) -> BezPath {
    let mut elements = path.elements().to_vec();
    let anchor_point = elements.get(anchor).copied().and_then(endpoint);
    let opposite = (!break_collinear)
        .then(|| {
            let [incoming, outgoing] = control_handles(path, anchor);
            if incoming.is_some_and(|c| c.index == control.index && c.second == control.second) {
                outgoing
            } else {
                incoming
            }
        })
        .flatten();
    let mirror = anchor_point.zip(opposite).and_then(|(center, other)| {
        let old_dir = control.point - center;
        let other_dir = other.point - center;
        let old_len = old_dir.hypot();
        let other_len = other_dir.hypot();
        let new_dir = point - center;
        let new_len = new_dir.hypot();
        if old_len < 1e-6 || other_len < 1e-6 || new_len < 1e-6 {
            return None;
        }
        let cross = (old_dir.cross(other_dir) / (old_len * other_len)).abs();
        let dot = old_dir.dot(other_dir);
        (cross < 0.05 && dot < 0.0).then_some((other, center - new_dir * (other_len / new_len)))
    });
    let apply = |elements: &mut [PathEl], target: Control, value: Point| {
        if let Some(element) = elements.get_mut(target.index) {
            *element = match *element {
                PathEl::CurveTo(a, _, end) if target.second => PathEl::CurveTo(a, value, end),
                PathEl::CurveTo(_, b, end) => PathEl::CurveTo(value, b, end),
                PathEl::QuadTo(_, end) => PathEl::QuadTo(value, end),
                other => other,
            };
        }
    };
    apply(&mut elements, control, point);
    if let Some((other, mirrored)) = mirror {
        apply(&mut elements, other, mirrored);
    }
    BezPath::from_vec(elements)
}

/// Test the centerline in project space. The projected stroke radius uses the
/// affine transform of the local stroke in the direction of the hit.
pub(crate) fn hits_curve(
    path: &BezPath,
    world: Affine,
    point: Point,
    tolerance: f64,
    stroke_radius: f64,
) -> bool {
    let [a, b, c, d, _, _] = world.as_coeffs();
    path.segments().any(|segment| {
        let segment = world * segment;
        let nearest = segment.nearest(point, 1e-3);
        if nearest.distance_sq <= tolerance * tolerance {
            return true;
        }
        if stroke_radius == 0.0 {
            return false;
        }
        let distance = nearest.distance_sq.sqrt();
        let normal = (point - segment.eval(nearest.t)) / distance;
        let radius =
            stroke_radius * (a * normal.x + b * normal.y).hypot(c * normal.x + d * normal.y);
        distance <= tolerance + radius
    })
}

/// Insert a new anchor point on the closest curve segment within `tolerance`, matching
/// `PointTool.addPoint` (smoothing straight segments automatically).
pub(crate) fn insert_point_on_curve(
    path: &BezPath,
    world: Affine,
    point: Point,
    tolerance: f64,
) -> Option<(BezPath, usize)> {
    let elements = path.elements();
    let mut start = Point::ORIGIN;
    let mut current = Point::ORIGIN;
    let mut best: Option<(usize, PathSeg, f64, f64)> = None;
    for (index, &element) in elements.iter().enumerate() {
        let seg = match element {
            PathEl::MoveTo(p) => {
                start = p;
                current = p;
                continue;
            }
            PathEl::LineTo(p) => {
                let s = PathSeg::Line(Line::new(current, p));
                current = p;
                s
            }
            PathEl::QuadTo(c, p) => {
                let s = PathSeg::Quad(QuadBez::new(current, c, p));
                current = p;
                s
            }
            PathEl::CurveTo(a, b, p) => {
                let s = PathSeg::Cubic(kurbo::CubicBez::new(current, a, b, p));
                current = p;
                s
            }
            PathEl::ClosePath => {
                if current.distance(start) < 1e-6 {
                    continue;
                }
                let s = PathSeg::Line(Line::new(current, start));
                current = start;
                s
            }
        };
        let nearest = (world * seg).nearest(point, 1e-3);
        if nearest.distance_sq <= tolerance * tolerance
            && best.is_none_or(|(_, _, _, d2)| nearest.distance_sq < d2)
        {
            best = Some((index, seg, nearest.t, nearest.distance_sq));
        }
    }
    let (index, seg, t, _) = best?;
    let t = t.clamp(0.01, 0.99);
    let first = seg.subsegment(0.0..t);
    let second = seg.subsegment(t..1.0);
    let was_line = matches!(seg, PathSeg::Line(_));
    let mut next = elements.to_vec();
    if matches!(elements[index], PathEl::ClosePath) {
        next.insert(index, seg_to_el(first));
        next.insert(index + 1, seg_to_el(second));
    } else {
        next[index] = seg_to_el(first);
        next.insert(index + 1, seg_to_el(second));
    }
    let mut result = BezPath::from_vec(next);
    if was_line {
        result = set_curved(&result, index, true);
    }
    Some((result, index))
}

/// Remove an anchor point from a path, returning `None` if fewer than 2 unique anchors remain.
pub(crate) fn remove_anchor(path: &BezPath, index: usize) -> Option<BezPath> {
    let mut elements = path.elements().to_vec();
    if index >= elements.len() || endpoint(elements[index]).is_none() {
        return Some(path.clone());
    }
    let range = subpath_range(&elements, index);
    if let Some((start, last_seg, is_closed)) = range
        && index == start
    {
        let coincides = closing_segment_coincides(&elements, start, last_seg, is_closed);
        if start + 1 > last_seg {
            return None;
        }
        let next_pos = endpoint(elements[start + 1])?;
        if coincides {
            // Update the closing segment endpoint to the new MoveTo before removing `start`.
            elements[last_seg] = match elements[last_seg] {
                PathEl::CurveTo(a, b, _) => PathEl::CurveTo(a, b, next_pos),
                PathEl::QuadTo(c, _) => PathEl::QuadTo(c, next_pos),
                PathEl::LineTo(_) => PathEl::LineTo(next_pos),
                other => other,
            };
        }
        elements.remove(start);
        if let Some(first) = elements.get_mut(start) {
            *first = PathEl::MoveTo(next_pos);
        }
    } else {
        elements.remove(index);
    }
    let result = BezPath::from_vec(elements);
    let anchor_count = unique_anchors(&result).len();
    (anchor_count >= 2).then_some(result)
}

/// Set an anchor to Curved or Pointed, supporting cyclic closed subpaths (including anchor 0 and
/// last corner of rectangles) and preserving adjacent anchors' control handles when pointing.
pub(crate) fn set_curved(path: &BezPath, index: usize, curved: bool) -> BezPath {
    let mut elements = path.elements().to_vec();
    let Some((start, mut last_seg, is_closed)) = subpath_range(&elements, index) else {
        return path.clone();
    };
    let Some(point) = elements.get(index).copied().and_then(endpoint) else {
        return path.clone();
    };
    let Some(start_pt) = endpoint(elements[start]) else {
        return path.clone();
    };
    let mut coincides = closing_segment_coincides(&elements, start, last_seg, is_closed);

    // If a closed subpath ends with an implicit closing line (e.g. rectangle `[M, L, L, L, Z]`)
    // and we're modifying anchor `start` or `last_seg`, materialize the explicit closing `LineTo(start_pt)`
    // before `ClosePath` so both incoming of `start` and outgoing of `last_seg` can carry handles.
    if is_closed && !coincides && (index == start || index == last_seg) && curved {
        elements.insert(last_seg + 1, PathEl::LineTo(start_pt));
        last_seg += 1;
        coincides = true;
    }

    // Resolve incoming segment (ends at `point`) and outgoing segment (starts at `point`).
    let in_seg: Option<(usize, Point)> = if index == start {
        if is_closed && coincides && last_seg > start {
            endpoint(elements[last_seg - 1]).map(|p| (last_seg, p))
        } else {
            None
        }
    } else {
        endpoint(elements[index - 1]).map(|p| (index, p))
    };

    let out_seg: Option<(usize, Point)> = if index < last_seg {
        endpoint(elements[index + 1]).map(|p| (index + 1, p))
    } else if is_closed && !coincides && last_seg > start {
        // Implicit closing straight line to `start_pt` (only reached when !curved, already straight)
        None
    } else {
        None
    };

    if curved {
        match (in_seg, out_seg) {
            (Some((in_idx, prev_pt)), Some((out_idx, next_pt))) => {
                let chord = next_pt - prev_pt;
                let chord_len = chord.hypot();
                let dir = if chord_len > 1e-6 {
                    chord / chord_len
                } else {
                    Vec2::ZERO
                };
                let prev_len = (point - prev_pt).hypot() * HANDLE_RATIO;
                let next_len = (next_pt - point).hypot() * HANDLE_RATIO;
                let in_handle = point - dir * prev_len;
                let out_handle = point + dir * next_len;

                let c1 = match elements[in_idx] {
                    PathEl::CurveTo(a, _, _) => a,
                    PathEl::QuadTo(q, _) => prev_pt + (q - prev_pt) * (2.0 / 3.0),
                    _ => prev_pt,
                };
                elements[in_idx] = PathEl::CurveTo(c1, in_handle, point);

                let c2 = match elements[out_idx] {
                    PathEl::CurveTo(_, b, _) => b,
                    PathEl::QuadTo(q, _) => next_pt + (q - next_pt) * (2.0 / 3.0),
                    _ => next_pt,
                };
                elements[out_idx] = PathEl::CurveTo(out_handle, c2, next_pt);
            }
            (Some((in_idx, prev_pt)), None) => {
                // Open path end anchor
                let in_handle = point + (prev_pt - point) * HANDLE_RATIO;
                let c1 = match elements[in_idx] {
                    PathEl::CurveTo(a, _, _) => a,
                    _ => prev_pt,
                };
                elements[in_idx] = PathEl::CurveTo(c1, in_handle, point);
            }
            (None, Some((out_idx, next_pt))) => {
                // Open path start anchor
                let out_handle = point + (next_pt - point) * HANDLE_RATIO;
                let c2 = match elements[out_idx] {
                    PathEl::CurveTo(_, b, _) => b,
                    _ => next_pt,
                };
                elements[out_idx] = PathEl::CurveTo(out_handle, c2, next_pt);
            }
            (None, None) => {}
        }
    } else {
        // Pointed: zero ONLY this anchor's incoming/outgoing handles, preserving neighbor handles!
        if let Some((in_idx, prev_pt)) = in_seg {
            let c1 = match elements[in_idx] {
                PathEl::CurveTo(a, _, _) => Some(a),
                _ => None,
            };
            elements[in_idx] = match c1 {
                Some(a) if a.distance(prev_pt) > COINCIDE_EPS => PathEl::CurveTo(a, point, point),
                _ => PathEl::LineTo(point),
            };
        }
        if let Some((out_idx, next_pt)) = out_seg {
            let c2 = match elements[out_idx] {
                PathEl::CurveTo(_, b, _) => Some(b),
                _ => None,
            };
            elements[out_idx] = match c2 {
                Some(b) if b.distance(next_pt) > COINCIDE_EPS => PathEl::CurveTo(point, b, next_pt),
                _ => PathEl::LineTo(next_pt),
            };
        }
    }

    BezPath::from_vec(elements)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_with_rule_matches_closed_winding_for_open_and_compound_paths() {
        let paths = [
            // Open triangle: implicit closing line must count exactly like `closed()`.
            BezPath::from_svg("M0 0 L100 0 L50 80").unwrap(),
            // Closed rectangle.
            rectangle(Point::new(0.0, 0.0), Point::new(100.0, 100.0)),
            // Two subpaths, one closed and one open.
            BezPath::from_svg("M0 0 L40 0 L40 40 L0 40 Z M60 60 L100 60 L100 100").unwrap(),
            // Curve-only open subpath.
            BezPath::from_svg("M0 0 C30 60 60 60 90 0").unwrap(),
            // Explicit closing line coinciding with the MoveTo.
            BezPath::from_svg("M0 0 L40 0 L40 40 L0 0 Z").unwrap(),
        ];
        let points = [
            Point::new(20.0, 20.0),
            Point::new(70.0, 70.0),
            Point::new(45.0, 10.0),
            Point::new(-10.0, -10.0),
            Point::new(50.0, 40.0),
            Point::new(45.0, 55.0),
            Point::new(200.0, 200.0),
        ];
        for path in &paths {
            for &point in &points {
                let w = closed(path).winding(point);
                assert_eq!(
                    contains_with_rule(path, point, false),
                    w != 0,
                    "{path:?} @ {point:?}"
                );
                assert_eq!(
                    contains_with_rule(path, point, true),
                    w.abs() % 2 == 1,
                    "{path:?} @ {point:?}"
                );
            }
        }
    }

    #[test]
    fn unique_anchors_dedups_coinciding_closing_endpoint_per_subpath() {
        let closed_curve = ellipse(Point::new(160.0, 100.0), Point::new(320.0, 260.0));
        assert_eq!(unique_anchors(&closed_curve).len(), 4);
        // Open path keeps both endpoints.
        let open = line(Point::new(0.0, 0.0), Point::new(10.0, 0.0));
        assert_eq!(unique_anchors(&open).len(), 2);
        // Two subpaths: one closed (3 anchors after dedup, anchors at 0..3) plus one open line.
        let compound = BezPath::from_svg("M0 0 L10 0 L10 10 L0 10 Z M20 20 L30 20").unwrap();
        let anchors = unique_anchors(&compound);
        assert_eq!(
            anchors,
            vec![
                (0, Point::new(0.0, 0.0)),
                (1, Point::new(10.0, 0.0)),
                (2, Point::new(10.0, 10.0)),
                (3, Point::new(0.0, 10.0)),
                (5, Point::new(20.0, 20.0)),
                (6, Point::new(30.0, 20.0)),
            ]
        );
    }

    #[test]
    fn move_points_matches_repeated_move_point() {
        let path = ellipse(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
        for indices in [vec![0usize], vec![1, 2], vec![0, 3], vec![0, 1, 2, 3]] {
            let delta = Vec2::new(7.0, -3.0);
            let mut expected = path.clone();
            for &index in &indices {
                let p = endpoint(expected.elements()[index]).unwrap();
                expected = move_point(&expected, index, p + delta);
            }
            assert_eq!(move_points(&path, &indices, delta), expected);
        }
    }

    #[test]
    fn erasing_part_of_an_ellipse_keeps_curved_segments() {
        let original = ellipse(Point::ORIGIN, Point::new(100.0, 100.0));
        let eraser = rectangle(Point::new(50.0, -10.0), Point::new(110.0, 110.0));
        let result = difference(&original, &eraser, false);
        assert!(
            result
                .iter()
                .any(|segment| matches!(segment, PathEl::CurveTo(..)))
        );
        assert!(result.winding(Point::new(25.0, 50.0)) != 0);
        assert_eq!(result.winding(Point::new(75.0, 50.0)), 0);
    }

    #[test]
    fn subtracts_a_hole_from_a_compound_path() {
        let outline = rectangle((0.0, 0.0).into(), (40.0, 40.0).into());
        let hole = ellipse((15.0, 15.0).into(), (25.0, 25.0).into());
        let result = difference(&outline, &hole, false);
        assert!(result.contains((2.0, 2.0).into()));
        assert!(!result.contains((20.0, 20.0).into()));
        assert_eq!(result.bounding_box(), outline.bounding_box());
    }

    #[test]
    fn moving_one_control_handle_keeps_other_path_points() {
        let path = BezPath::from_svg("M0 0 C0 5 5 5 5 10 C5 15 10 15 10 20").unwrap();
        let outgoing = control_handles(&path, 1)[1].unwrap();
        let moved = move_control(&path, 1, outgoing, (7.0, 14.0).into(), true);
        assert_eq!(
            moved,
            BezPath::from_svg("M0 0 C0 5 5 5 5 10 C7 14 10 15 10 20").unwrap()
        );
    }

    #[test]
    fn moving_collinear_control_handle_mirrors_opposite_unless_alt_held() {
        let path = BezPath::from_svg("M0 0 C0 5 5 5 5 10 C5 15 10 15 10 20").unwrap();
        let outgoing = control_handles(&path, 1)[1].unwrap();
        let mirrored = move_control(&path, 1, outgoing, (10.0, 10.0).into(), false);
        let handles = control_handles(&mirrored, 1);
        let incoming = handles[0].unwrap().point;
        assert!((incoming.x - 0.0).abs() < 1e-6);
        assert!((incoming.y - 10.0).abs() < 1e-6);
    }

    #[test]
    fn eraser_splits_rectangle_into_two_independent_shapes() {
        let rect = rectangle((0.0, 0.0).into(), (100.0, 40.0).into());
        let cut = rectangle((45.0, -10.0).into(), (55.0, 50.0).into());
        let pieces = difference_contours(&rect, &cut, false);
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().any(|p| p.contains((20.0, 20.0).into())));
        assert!(pieces.iter().any(|p| p.contains((80.0, 20.0).into())));
    }

    #[test]
    fn inserting_and_removing_anchor_updates_path() {
        let path = rectangle((0.0, 0.0).into(), (100.0, 100.0).into());
        let (divided, inserted) =
            insert_point_on_curve(&path, Affine::IDENTITY, (50.0, 0.0).into(), 4.0).unwrap();
        assert!(divided.elements().len() > path.elements().len());
        let removed = remove_anchor(&divided, inserted).unwrap();
        assert_eq!(removed.elements().len(), path.elements().len());
    }

    #[test]
    fn moving_an_anchor_moves_the_adjacent_control_handles() {
        let original = BezPath::from_svg("M0 0 C0 5 5 5 5 10 C5 15 10 15 10 20").unwrap();
        let moved = move_point(&original, 1, (10.0, 10.0).into());
        assert_eq!(
            moved,
            BezPath::from_svg("M0 0 C0 5 10 5 10 10 C10 15 10 15 10 20").unwrap(),
        );
    }

    #[test]
    fn closed_circle_anchor0_move_stays_closed_and_pointed_preserves_neighbor() {
        let circle = ellipse(Point::new(160.0, 100.0), Point::new(320.0, 260.0));
        assert_eq!(unique_anchors(&circle).len(), 4);
        let p0 = endpoint(circle.elements()[0]).unwrap();
        let moved = move_point(&circle, 0, p0 + Vec2::new(50.0, -30.0));
        let new_m = endpoint(moved.elements()[0]).unwrap();
        let last_seg_end = endpoint(moved.elements()[moved.elements().len() - 2]).unwrap();
        assert!(new_m.distance(last_seg_end) < 1e-6);

        // Pointing anchor 1 must preserve anchor 0's outgoing handle!
        let before_c1 = match circle.elements()[1] {
            PathEl::CurveTo(c1, _, _) => c1,
            _ => panic!("expected cubic"),
        };
        let pointed = set_curved(&circle, 1, false);
        match pointed.elements()[1] {
            PathEl::CurveTo(c1, c2, end) => {
                assert!(c1.distance(before_c1) < 1e-6);
                assert!(c2.distance(end) < 1e-6);
            }
            other => panic!("expected cubic preserving neighbor handle, got {other:?}"),
        }
    }

    #[test]
    fn cyclic_set_curved_works_on_rect_corner0_and_corner3() {
        let rect = rectangle(Point::new(0.0, 0.0), Point::new(100.0, 100.0));
        let c0 = set_curved(&rect, 0, true);
        assert!(control_handles(&c0, 0)[0].is_some());
        assert!(control_handles(&c0, 0)[1].is_some());
        let c3 = set_curved(&rect, 3, true);
        assert!(control_handles(&c3, 3)[0].is_some());
        assert!(control_handles(&c3, 3)[1].is_some());
    }

    #[test]
    fn split_open_path_splits_line_cleanly_into_two() {
        let line_path = line(Point::new(0.0, 50.0), Point::new(100.0, 50.0));
        let eraser = rectangle(Point::new(40.0, 30.0), Point::new(60.0, 70.0));
        let parts = split_open_path_by_polygon(&line_path, &eraser);
        assert_eq!(parts.len(), 2);
        assert_eq!(endpoint(parts[0].elements()[0]).unwrap().x, 0.0);
        assert!((endpoint(parts[0].elements()[1]).unwrap().x - 40.0).abs() < 1.0);
        assert!((endpoint(parts[1].elements()[0]).unwrap().x - 60.0).abs() < 1.0);
        assert_eq!(endpoint(parts[1].elements()[1]).unwrap().x, 100.0);
    }

    #[test]
    fn path_intersects_rect_partial_edge_and_hollow_interior() {
        let rect_path = rectangle(Point::new(100.0, 100.0), Point::new(200.0, 200.0));
        // Partial marquee crossing left edge
        assert!(path_intersects_rect(
            &rect_path,
            Rect::new(80.0, 120.0, 120.0, 180.0)
        ));
        // Small marquee strictly inside hollow interior touching no edges
        assert!(!path_intersects_rect(
            &rect_path,
            Rect::new(130.0, 130.0, 170.0, 170.0)
        ));
    }
}
