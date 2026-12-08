//! Spec 012: pure geometry of the observation workspace (no egui state, no engine).
//!
//! Three separate operations (spec §8): resizing a panel changes only the local area,
//! "Ajustar" changes only the visual scale, and the browser viewport is never touched
//! here. Every size is in logical points; viewports are CSS pixels.

use eframe::egui::{Rect, Vec2, pos2, vec2};
use nautaz_theme::density;

/// Keyboard step of a splitter (arrow keys), in points.
pub const SPLITTER_STEP: f32 = 16.0;

/// Chrome of one observation panel around its page: 1 px borders, identity row, URL row
/// and technical footer.
pub const PANEL_CHROME: Vec2 = vec2(
    2.0,
    density::PANEL_TITLE_HEIGHT + density::PANEL_URL_HEIGHT + density::PANEL_FOOTER_HEIGHT + 2.0,
);

/// Orientative minimum of a panel (spec §13).
pub const MIN_PANEL: Vec2 = vec2(density::MIN_PANEL.0, density::MIN_PANEL.1);

/// Rows shrink down to this height before the mosaic scrolls locally (spec §13: the
/// 220 px minimum is orientative; a short window, or one with the inspector open, keeps
/// every panel visible with a smaller page instead of hiding rows below the fold).
pub const SCROLL_ROW_HEIGHT: f32 = 160.0;

/// Minimum cell the balanced grid plans for: the panel width and the row height at which
/// the mosaic starts scrolling.
pub const GRID_MIN: Vec2 = vec2(density::MIN_PANEL.0, SCROLL_ROW_HEIGHT);

/// Visual scale that fits a `viewport` (CSS px) inside `area`: `min(A/W, B/H)`, capped at
/// 100 % unless `upscale`. Zero for an empty viewport or area.
pub fn fit_scale(viewport: (u32, u32), area: Vec2, upscale: bool) -> f32 {
    let (w, h) = viewport;
    if w == 0 || h == 0 || area.x <= 0.0 || area.y <= 0.0 {
        return 0.0;
    }
    let scale = (area.x / w as f32).min(area.y / h as f32);
    if upscale { scale } else { scale.min(1.0) }
}

/// Rect of the page drawn at `scale`, centered in `area` (neutral margins around it).
pub fn letterbox(area: Rect, viewport: (u32, u32), scale: f32) -> Rect {
    let size = vec2(viewport.0 as f32, viewport.1 as f32) * scale;
    Rect::from_center_size(area.center(), size)
}

/// Percentage shown as "Vista N %".
pub fn percent(scale: f32) -> u32 {
    (scale.max(0.0) * 100.0).round() as u32
}

/// A viewport taller than wide (phones, portrait tablets).
pub fn is_portrait(viewport: (u32, u32)) -> bool {
    viewport.1 > viewport.0
}

/// Area left for the page inside a panel of `panel` size.
pub fn image_area(panel: Vec2) -> Vec2 {
    (panel - PANEL_CHROME).max(Vec2::ZERO)
}

/// Columns and rows of a balanced mosaic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
}

/// Balanced mosaic for `viewports` in `area`: the shape whose smallest fitted page is the
/// largest, with fewer empty cells on ties. More columns are only tried while a cell keeps
/// `min.x`.
pub fn best_grid(viewports: &[(u32, u32)], area: Vec2, gap: f32, min: Vec2) -> Grid {
    let n = viewports.len().max(1);
    let mut best = Grid { cols: 1, rows: n };
    let mut best_score = (f32::MIN, usize::MAX);
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let cell = vec2(
            (area.x - gap * (cols - 1) as f32) / cols as f32,
            (area.y - gap * (rows - 1) as f32) / rows as f32,
        );
        if cols > 1 && cell.x < min.x {
            break;
        }
        // Rows under the minimum height scroll, so score them at that height.
        let cell = vec2(cell.x, cell.y.max(min.y));
        let smallest = viewports
            .iter()
            .map(|v| fit_scale(*v, image_area(cell), true))
            .fold(f32::MAX, f32::min);
        let smallest = if viewports.is_empty() { 0.0 } else { smallest };
        // Round so float noise does not beat the empty-cell tie-break.
        let score = ((smallest * 1000.0).round(), cols * rows - n);
        if score.0 > best_score.0 || (score.0 == best_score.0 && score.1 < best_score.1) {
            best_score = score;
            best = Grid { cols, rows };
        }
    }
    best
}

/// Height the mosaic needs: the area, or more when rows would fall under `min_height`
/// (the workspace then scrolls locally; the document never does).
pub fn content_height(grid: Grid, area_height: f32, gap: f32, min_height: f32) -> f32 {
    let rows = grid.rows.max(1) as f32;
    area_height.max(rows * min_height + gap * (rows - 1.0))
}

/// `n` fractions that sum to 1: the saved ones when they match, equal ones otherwise.
pub fn fractions(saved: Option<&[f32]>, n: usize) -> Vec<f32> {
    let equal = vec![1.0 / n.max(1) as f32; n];
    let Some(saved) = saved.filter(|s| s.len() == n) else {
        return equal;
    };
    if saved.iter().any(|f| !f.is_finite() || *f <= 0.0) {
        return equal;
    }
    let sum: f32 = saved.iter().sum();
    saved.iter().map(|f| f / sum).collect()
}

/// Cells of `grid` in row-major order, sized by column/row fractions.
pub fn cells(grid: Grid, cols: &[f32], rows: &[f32], area: Rect, gap: f32) -> Vec<Rect> {
    let spans = |fractions: &[f32], start: f32, length: f32| -> Vec<(f32, f32)> {
        let usable = (length - gap * (fractions.len().saturating_sub(1)) as f32).max(0.0);
        let mut at = start;
        fractions
            .iter()
            .map(|f| {
                let size = usable * f;
                let span = (at, size);
                at += size + gap;
                span
            })
            .collect()
    };
    let xs = spans(
        &cols[..grid.cols.min(cols.len())],
        area.left(),
        area.width(),
    );
    let ys = spans(
        &rows[..grid.rows.min(rows.len())],
        area.top(),
        area.height(),
    );
    let mut out = Vec::with_capacity(xs.len() * ys.len());
    for (y, h) in &ys {
        for (x, w) in &xs {
            out.push(Rect::from_min_size(
                eframe::egui::pos2(*x, *y),
                vec2(*w, *h),
            ));
        }
    }
    out
}

/// Panels in the last row of `grid` holding `n` spaces (`cols` when the grid is full).
pub fn last_row_count(grid: Grid, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    n - grid.cols * (grid.rows.saturating_sub(1))
}

/// `n` panel rects for `grid`, without empty cells: full rows follow the column
/// fractions; a partial last row shares the whole width by its own `last` fractions.
pub fn fill_cells(
    grid: Grid,
    n: usize,
    cols: &[f32],
    rows: &[f32],
    last: &[f32],
    area: Rect,
    gap: f32,
) -> Vec<Rect> {
    let grid = Grid {
        cols: grid.cols.max(1),
        rows: grid.rows.max(1),
    };
    let cols = fractions(Some(cols), grid.cols);
    let rows = fractions(Some(rows), grid.rows);
    let mut out = cells(grid, &cols, &rows, area, gap);
    let tail = last_row_count(grid, n);
    if n == 0 || tail >= grid.cols {
        out.truncate(n);
        return out;
    }
    out.truncate(grid.cols * (grid.rows - 1));
    let row = Rect::from_min_max(
        pos2(
            area.left(),
            out.last().map_or(area.top(), |r| r.bottom() + gap),
        ),
        area.right_bottom(),
    );
    let row = if grid.rows == 1 { area } else { row };
    let shares = fractions(Some(last), tail);
    out.extend(cells(
        Grid {
            cols: tail,
            rows: 1,
        },
        &shares,
        &[1.0],
        row,
        gap,
    ));
    out
}

/// Main (landscape) and side (portrait column) regions of the mixed layout; `main` is the
/// main region's share of the width without the gap, clamped to 10–90 %.
pub fn mixed_regions(area: Rect, main: f32, gap: f32) -> (Rect, Rect) {
    let share = if main.is_finite() {
        main.clamp(0.1, 0.9)
    } else {
        0.5
    };
    let main_w = (area.width() - gap).max(0.0) * share;
    let main_rect = Rect::from_min_size(area.min, vec2(main_w, area.height()));
    let side_rect = Rect::from_min_max(pos2(main_rect.right() + gap, area.top()), area.max);
    (main_rect, side_rect)
}

/// Moves the boundary after `index` by `delta` points. `total` is the length shared by all
/// fractions (gaps excluded). Both neighbours keep at least `min` (or split evenly when the
/// pair is smaller than `2 * min`). Returns whether anything changed.
pub fn drag_boundary(
    fractions: &mut [f32],
    index: usize,
    delta: f32,
    total: f32,
    min: f32,
) -> bool {
    if index + 1 >= fractions.len() || total <= 0.0 || !delta.is_finite() {
        return false;
    }
    let a = fractions[index] * total;
    let pair = a + fractions[index + 1] * total;
    let new_a = if pair < 2.0 * min {
        pair / 2.0
    } else {
        (a + delta).clamp(min, pair - min)
    };
    if (new_a - a).abs() < 0.01 {
        return false;
    }
    fractions[index] = new_a / total;
    fractions[index + 1] = (pair - new_a) / total;
    true
}

/// Layout preference of the workspace (persisted).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DistributionPref {
    /// Mixed when portrait and landscape spaces coexist, balanced otherwise.
    #[default]
    Auto,
    Grid,
    Mixed,
}

impl DistributionPref {
    pub const OPTIONS: [DistributionPref; 3] = [
        DistributionPref::Auto,
        DistributionPref::Grid,
        DistributionPref::Mixed,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            DistributionPref::Auto => "auto",
            DistributionPref::Grid => "grid",
            DistributionPref::Mixed => "mixed",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::OPTIONS.into_iter().find(|o| o.as_str() == value)
    }
}

/// Indices of landscape (`main`) and portrait (`side`) spaces when both kinds exist.
pub fn mixed_partition(viewports: &[(u32, u32)]) -> Option<(Vec<usize>, Vec<usize>)> {
    let (side, main): (Vec<usize>, Vec<usize>) =
        (0..viewports.len()).partition(|i| is_portrait(viewports[*i]));
    (!side.is_empty() && !main.is_empty()).then_some((main, side))
}

/// Whether the workspace draws the mixed layout for this preference and these spaces.
pub fn use_mixed(pref: DistributionPref, viewports: &[(u32, u32)]) -> bool {
    pref != DistributionPref::Grid && mixed_partition(viewports).is_some()
}

/// Spec 043-A: with review groups open, «Automática» keeps the grid so the members of a
/// group stay side by side in their order (mobile, tablet, desktop); «Mixta» chosen by the
/// person still splits portrait and landscape.
pub fn use_mixed_with_groups(
    pref: DistributionPref,
    viewports: &[(u32, u32)],
    has_groups: bool,
) -> bool {
    match pref {
        DistributionPref::Auto if has_groups => false,
        _ => use_mixed(pref, viewports),
    }
}

/// Share of the width the portrait column takes by default: the panels at full height,
/// side by side, clamped to 15–50 % of `area`.
pub fn side_fraction(side: &[(u32, u32)], area: Vec2, gap: f32) -> f32 {
    if area.x <= 0.0 {
        return 0.5;
    }
    let image_height = (area.y - PANEL_CHROME.y).max(0.0);
    let natural: f32 = side
        .iter()
        .map(|(w, h)| image_height * *w as f32 / (*h).max(1) as f32 + PANEL_CHROME.x + gap)
        .sum();
    (natural / area.x).clamp(0.15, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESKTOP: (u32, u32) = (1280, 800);
    const PHONE: (u32, u32) = (390, 844);

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn spec012_fit_scale_is_min_of_both_axes_and_capped() {
        // 640×400 area for 1280×800: exactly 50 %.
        assert!(close(fit_scale(DESKTOP, vec2(640.0, 400.0), false), 0.5));
        // Height limits: 1000×400 still gives 50 %.
        assert!(close(fit_scale(DESKTOP, vec2(1000.0, 400.0), false), 0.5));
        // Portrait in a wide area: limited by height.
        assert!(close(fit_scale(PHONE, vec2(800.0, 422.0), false), 0.5));
        // Never above 100 % when fitting; upscale only on request.
        assert!(close(fit_scale(DESKTOP, vec2(2560.0, 1600.0), false), 1.0));
        assert!(close(fit_scale(DESKTOP, vec2(2560.0, 1600.0), true), 2.0));
        assert_eq!(fit_scale((0, 800), vec2(100.0, 100.0), false), 0.0);
        assert_eq!(fit_scale(DESKTOP, vec2(0.0, 100.0), false), 0.0);
        assert_eq!(percent(0.4449), 44);
        assert_eq!(percent(0.455), 46);
    }

    #[test]
    fn spec012_letterbox_keeps_aspect_and_centers() {
        let area = Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 400.0));
        let scale = fit_scale(PHONE, area.size(), false);
        let rect = letterbox(area, PHONE, scale);
        assert!(close(rect.height(), 400.0));
        assert!(close(rect.width() / rect.height(), 390.0 / 844.0));
        assert!(close(rect.center().x, area.center().x));
        assert!(close(rect.center().y, area.center().y));
        assert!(area.contains_rect(rect.shrink(0.01)));
    }

    #[test]
    fn spec012_panel_resize_never_changes_the_viewport_only_the_scale() {
        // Resizing a panel recomputes the visual scale from the same viewport.
        let small = fit_scale(DESKTOP, image_area(vec2(400.0, 400.0)), false);
        let large = fit_scale(DESKTOP, image_area(vec2(900.0, 700.0)), false);
        assert!(large > small);
        assert!(is_portrait(PHONE) && !is_portrait(DESKTOP) && !is_portrait((800, 800)));
        let area = image_area(vec2(300.0, 200.0));
        assert!(close(area.x, 298.0));
        assert!(close(area.y, 200.0 - PANEL_CHROME.y));
        assert_eq!(image_area(vec2(1.0, 1.0)), Vec2::ZERO);
    }

    #[test]
    fn spec012_balanced_grid_prefers_the_largest_smallest_page() {
        let area = vec2(1500.0, 850.0);
        assert_eq!(
            best_grid(&[DESKTOP], area, 8.0, MIN_PANEL),
            Grid { cols: 1, rows: 1 }
        );
        assert_eq!(
            best_grid(&[DESKTOP; 2], area, 8.0, MIN_PANEL),
            Grid { cols: 2, rows: 1 }
        );
        assert_eq!(
            best_grid(&[DESKTOP; 4], area, 8.0, MIN_PANEL),
            Grid { cols: 2, rows: 2 }
        );
        // A narrow workspace stacks instead of going under the minimum width.
        assert_eq!(
            best_grid(&[DESKTOP; 3], vec2(500.0, 900.0), 8.0, MIN_PANEL),
            Grid { cols: 1, rows: 3 }
        );
        assert_eq!(
            best_grid(&[], area, 8.0, MIN_PANEL),
            Grid { cols: 1, rows: 1 }
        );
        // Eight spaces stay inside the supported maximum.
        let g = best_grid(&[DESKTOP; 8], vec2(1800.0, 950.0), 8.0, MIN_PANEL);
        assert!(g.cols * g.rows >= 8 && g.cols * g.rows < 8 + g.cols);
    }

    #[test]
    fn spec012_short_workspace_keeps_two_rows_instead_of_scrolling_three() {
        // 1024×768 with the inspector open: 800×372 for three desktop pages.
        let area = vec2(800.0, 372.0);
        let grid = best_grid(&[DESKTOP; 3], area, 8.0, GRID_MIN);
        assert_eq!(grid, Grid { cols: 2, rows: 2 });
        assert_eq!(content_height(grid, area.y, 8.0, GRID_MIN.y), area.y);
    }

    #[test]
    fn spec012_short_workspaces_shrink_rows_before_scrolling() {
        // 1024×768 with the inspector open leaves ~372 px: two rows still fit.
        let g = Grid { cols: 2, rows: 2 };
        assert_eq!(content_height(g, 372.0, 8.0, SCROLL_ROW_HEIGHT), 372.0);
        // Three rows of 160 do not: then it scrolls locally.
        let g = Grid { cols: 1, rows: 3 };
        assert_eq!(
            content_height(g, 372.0, 8.0, SCROLL_ROW_HEIGHT),
            3.0 * SCROLL_ROW_HEIGHT + 16.0
        );
        const { assert!(SCROLL_ROW_HEIGHT < MIN_PANEL.y && SCROLL_ROW_HEIGHT > PANEL_CHROME.y + 60.0) };
    }

    #[test]
    fn spec012_content_scrolls_only_when_rows_fall_under_the_minimum() {
        let g = Grid { cols: 1, rows: 3 };
        assert_eq!(content_height(g, 900.0, 8.0, 220.0), 900.0);
        assert_eq!(content_height(g, 500.0, 8.0, 220.0), 3.0 * 220.0 + 16.0);
    }

    #[test]
    fn spec012_cells_follow_fractions_and_gaps() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(808.0, 408.0));
        let grid = Grid { cols: 2, rows: 2 };
        let cols = fractions(Some(&[0.25, 0.75]), 2);
        let rows = fractions(None, 2);
        let c = cells(grid, &cols, &rows, area, 8.0);
        assert_eq!(c.len(), 4);
        assert!(close(c[0].width(), 200.0) && close(c[1].width(), 600.0));
        assert!(close(c[1].left(), 208.0));
        assert!(close(c[2].top(), 208.0) && close(c[2].height(), 200.0));
        assert!(close(c[3].right(), 808.0) && close(c[3].bottom(), 408.0));
        // A saved set of the wrong length falls back to equal parts; sums are 1.
        assert_eq!(fractions(Some(&[1.0]), 3), vec![1.0 / 3.0; 3]);
        let normalized = fractions(Some(&[2.0, 2.0]), 2);
        assert!(close(normalized[0], 0.5));
        assert_eq!(fractions(Some(&[0.0, 1.0]), 2), vec![0.5, 0.5]);
    }

    #[test]
    fn spec012_splitter_moves_one_boundary_and_respects_minimums() {
        let mut f = vec![0.5, 0.5];
        assert!(drag_boundary(&mut f, 0, 100.0, 1000.0, 280.0));
        assert!(close(f[0], 0.6) && close(f[1], 0.4));
        // Clamped so the right side keeps 280.
        drag_boundary(&mut f, 0, 1000.0, 1000.0, 280.0);
        assert!(close(f[1], 0.28) && close(f[0] + f[1], 1.0));
        // No change at the clamp, or for an invalid index.
        assert!(!drag_boundary(&mut f, 0, 50.0, 1000.0, 280.0));
        assert!(!drag_boundary(&mut f, 1, 50.0, 1000.0, 280.0));
        // Three columns: only the pair around the boundary changes.
        let mut three = vec![1.0 / 3.0; 3];
        drag_boundary(&mut three, 1, -60.0, 900.0, 100.0);
        assert!(close(three[0], 1.0 / 3.0));
        assert!(close(three[1], 240.0 / 900.0) && close(three[2], 360.0 / 900.0));
        // A pair smaller than two minimums splits evenly.
        let mut tight = vec![0.5, 0.5];
        drag_boundary(&mut tight, 0, 30.0, 400.0, 280.0);
        assert!(close(tight[0], 0.5));
    }

    #[test]
    fn spec012_mixed_reserves_a_column_for_portrait_spaces() {
        let spaces = [DESKTOP, PHONE, DESKTOP];
        assert_eq!(mixed_partition(&spaces), Some((vec![0, 2], vec![1])));
        assert_eq!(mixed_partition(&[DESKTOP, DESKTOP]), None);
        assert_eq!(mixed_partition(&[PHONE, PHONE]), None);
        assert!(use_mixed(DistributionPref::Auto, &spaces));
        assert!(use_mixed(DistributionPref::Mixed, &spaces));
        assert!(!use_mixed(DistributionPref::Grid, &spaces));
        assert!(!use_mixed(DistributionPref::Mixed, &[DESKTOP]));
        // Spec 043-A: a review group keeps «Automática» on the grid; «Mixta» still splits.
        assert!(!use_mixed_with_groups(
            DistributionPref::Auto,
            &spaces,
            true
        ));
        assert!(use_mixed_with_groups(
            DistributionPref::Auto,
            &spaces,
            false
        ));
        assert!(use_mixed_with_groups(
            DistributionPref::Mixed,
            &spaces,
            true
        ));
        assert!(!use_mixed_with_groups(
            DistributionPref::Grid,
            &spaces,
            true
        ));
        // One phone at full height in a 1600×900 workspace: about a fifth of the width.
        let share = side_fraction(&[PHONE], vec2(1600.0, 900.0), 8.0);
        let natural = (900.0 - PANEL_CHROME.y) * 390.0 / 844.0 + PANEL_CHROME.x;
        assert!(close(share, (natural + 8.0) / 1600.0), "{share}");
        assert!(close(
            side_fraction(&[PHONE; 6], vec2(1600.0, 900.0), 8.0),
            0.5
        ));
        assert!(close(
            side_fraction(&[PHONE], vec2(4000.0, 300.0), 8.0),
            0.15
        ));
    }

    /// Every rect inside `area`, no two overlapping, and each row of rects spanning the
    /// full width with exactly `gap` between neighbours; rows span the full height.
    fn assert_tiles(rects: &[Rect], area: Rect, gap: f32, label: &str) {
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.width() > 0.0 && a.height() > 0.0,
                "{label}: empty rect {i}"
            );
            assert!(
                area.expand(0.01).contains_rect(*a),
                "{label}: {a:?} outside"
            );
            for b in &rects[i + 1..] {
                let overlap = a.intersect(*b);
                assert!(
                    overlap.width() <= 0.01 || overlap.height() <= 0.01,
                    "{label}: {a:?} overlaps {b:?}"
                );
            }
        }
        let mut rows: Vec<Vec<Rect>> = Vec::new();
        for r in rects {
            match rows.iter_mut().find(|row| close(row[0].top(), r.top())) {
                Some(row) => row.push(*r),
                None => rows.push(vec![*r]),
            }
        }
        rows.sort_by(|a, b| a[0].top().total_cmp(&b[0].top()));
        for row in &mut rows {
            row.sort_by(|a, b| a.left().total_cmp(&b.left()));
            assert!(
                close(row[0].left(), area.left()),
                "{label}: row starts late"
            );
            assert!(
                close(row.last().unwrap().right(), area.right()),
                "{label}: empty space at the end of a row {row:?}"
            );
            for pair in row.windows(2) {
                assert!(close(pair[1].left() - pair[0].right(), gap), "{label}: gap");
                assert!(
                    close(pair[0].height(), pair[1].height()),
                    "{label}: ragged row"
                );
            }
        }
        assert!(close(rows[0][0].top(), area.top()), "{label}: top");
        assert!(
            close(rows.last().unwrap()[0].bottom(), area.bottom()),
            "{label}: bottom"
        );
        for pair in rows.windows(2) {
            assert!(
                close(pair[1][0].top() - pair[0][0].bottom(), gap),
                "{label}: row gap"
            );
        }
    }

    #[test]
    fn spec012_partial_last_row_fills_the_width_for_every_count() {
        let gap = 8.0;
        for area_size in [
            vec2(1500.0, 850.0),
            vec2(1000.0, 700.0),
            vec2(1900.0, 950.0),
        ] {
            let area = Rect::from_min_size(pos2(4.0, 6.0), area_size);
            for n in 1..=8 {
                let viewports = vec![DESKTOP; n];
                let grid = best_grid(&viewports, area.size(), gap, MIN_PANEL);
                let cols = fractions(None, grid.cols);
                let rows = fractions(None, grid.rows);
                let last = fractions(None, last_row_count(grid, n));
                let rects = fill_cells(grid, n, &cols, &rows, &last, area, gap);
                assert_eq!(rects.len(), n, "{n} spaces in {area_size:?}");
                assert_tiles(&rects, area, gap, &format!("{n} in {area_size:?} {grid:?}"));
            }
        }
    }

    #[test]
    fn spec012_last_row_count_and_full_grids_keep_column_fractions() {
        assert_eq!(last_row_count(Grid { cols: 2, rows: 2 }, 3), 1);
        assert_eq!(last_row_count(Grid { cols: 3, rows: 2 }, 5), 2);
        assert_eq!(last_row_count(Grid { cols: 3, rows: 3 }, 7), 1);
        assert_eq!(last_row_count(Grid { cols: 2, rows: 2 }, 4), 2);
        assert_eq!(last_row_count(Grid { cols: 1, rows: 1 }, 1), 1);
        assert_eq!(last_row_count(Grid { cols: 2, rows: 1 }, 0), 0);
        // A full grid is exactly `cells`, so saved column splitters still apply.
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(808.0, 408.0));
        let grid = Grid { cols: 2, rows: 2 };
        let cols = fractions(Some(&[0.25, 0.75]), 2);
        let rows = fractions(None, 2);
        let full = fill_cells(grid, 4, &cols, &rows, &cols, area, 8.0);
        assert_eq!(full, cells(grid, &cols, &rows, area, 8.0));
        // Three in 2×2: the full row keeps its columns, the last panel takes the width.
        let three = fill_cells(grid, 3, &cols, &rows, &[1.0], area, 8.0);
        assert!(close(three[0].width(), 200.0) && close(three[1].width(), 600.0));
        assert!(close(three[2].width(), 808.0) && close(three[2].left(), 0.0));
        // The last row has its own fractions (its own splitter).
        let grid = Grid { cols: 3, rows: 2 };
        let five = fill_cells(
            grid,
            5,
            &fractions(None, 3),
            &rows,
            &fractions(Some(&[0.25, 0.75]), 2),
            area,
            8.0,
        );
        assert!(close(five[3].width(), 200.0) && close(five[4].width(), 600.0));
        assert!(close(five[4].right(), 808.0));
        // Fractions of the wrong length fall back to equal shares.
        let even = fill_cells(grid, 5, &[1.0], &[1.0], &[1.0], area, 8.0);
        assert_eq!(even.len(), 5);
        assert!(close(even[3].width(), even[4].width()));
    }

    #[test]
    fn spec012_mixed_regions_fill_the_area_with_desktop_and_mobile_mixes() {
        let gap = 8.0;
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 900.0));
        for (main_n, side_n) in [
            (1, 1),
            (2, 1),
            (3, 1),
            (2, 2),
            (3, 2),
            (5, 3),
            (1, 7),
            (7, 1),
        ] {
            let side_vps = vec![PHONE; side_n];
            let share = side_fraction(&side_vps, area.size(), gap);
            let (main_rect, side_rect) = mixed_regions(area, 1.0 - share, gap);
            assert!(close(main_rect.left(), area.left()) && close(side_rect.right(), area.right()));
            assert!(close(side_rect.left() - main_rect.right(), gap));
            assert!(
                close(main_rect.height(), area.height())
                    && close(side_rect.height(), area.height())
            );
            let mut all = Vec::new();
            for (rect, vps) in [(main_rect, vec![DESKTOP; main_n]), (side_rect, side_vps)] {
                let grid = best_grid(&vps, rect.size(), gap, MIN_PANEL);
                let rects = fill_cells(
                    grid,
                    vps.len(),
                    &fractions(None, grid.cols),
                    &fractions(None, grid.rows),
                    &fractions(None, last_row_count(grid, vps.len())),
                    rect,
                    gap,
                );
                assert_eq!(rects.len(), vps.len());
                assert_tiles(&rects, rect, gap, &format!("{main_n}+{side_n}"));
                all.extend(rects);
            }
            // The portrait column keeps a narrow, tall column (mobile stays mobile).
            assert!(side_rect.width() <= main_rect.width() + 0.01 || side_n > main_n);
            assert_eq!(all.len(), main_n + side_n);
        }
        // An out-of-range fraction is clamped so both regions stay usable.
        let (main_rect, side_rect) = mixed_regions(area, 1.5, gap);
        assert!(main_rect.width() > 0.0 && side_rect.width() > 0.0);
    }

    #[test]
    fn spec012_distribution_pref_round_trips() {
        for option in DistributionPref::OPTIONS {
            assert_eq!(DistributionPref::parse(option.as_str()), Some(option));
        }
        assert_eq!(DistributionPref::parse("tiles"), None);
        assert_eq!(DistributionPref::default(), DistributionPref::Auto);
    }
}
