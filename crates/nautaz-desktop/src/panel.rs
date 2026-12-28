//! Spec 012 workspace: docked observation panels, splitters and the compact chrome of
//! each space (identity row, URL row, page surface, technical footer).
//!
//! The page is only ever scaled locally (`workspace::fit_scale`) and letterboxed on a
//! neutral surface. No input reaches a browser: clicks select, double-clicks focus, the
//! wheel scrolls a local view. The browser viewport is only shown, never changed here.

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::observe::{self, SecurityIcon, ViewportKind};
use crate::shell::{
    Icon, ShellActions, SpaceView, Zoom, elided, focus_ring, icon_button, icon_phase, state_color,
};
use crate::workspace::{self, Grid};
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Color32, FontFamily, FontId, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use nautaz_runtime::window::SharedSurface;
use nautaz_theme::{self as theme, density};

/// Smallest share a splitter leaves to each side of a boundary, in points.
const SPLIT_MIN: f32 = 200.0;
/// Below this panel width the footer drops memory (still in its tooltip and menu).
const NARROW_PANEL: f32 = 380.0;

/// Splitter target: which fractions it moves.
struct Split<'a> {
    key: String,
    index: usize,
    count: usize,
    total: f32,
    /// Boundary between columns (drag horizontally) or rows.
    columns: bool,
    name: &'a str,
}

impl Viewer {
    /// Draws the workspace below the toolbar. `visible` are indices into `spaces`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn workspace(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        spaces: &[SpaceView],
        surfaces: &[SharedSurface],
        visible: &[usize],
        maximized: Option<&str>,
    ) -> ShellActions {
        let mut actions = ShellActions::default();
        let area = ui.available_rect_before_wrap();
        self.view.scrolls = false;
        // The image area a focused panel gets: what `layout fitViewport` fits to.
        let focus_area = workspace::image_area(area.size());
        self.layout
            .lock()
            .unwrap()
            .set_area(focus_area.x, focus_area.y);

        if spaces.is_empty() {
            // Spec 057 (N13): with no space open, the workspace is «Inicio».
            self.home_page(ui, area, locale, palette);
            return actions;
        }
        if let Some(focused) = maximized
            && let Some(index) = spaces.iter().position(|s| s.id == focused)
        {
            self.panel(
                ctx,
                ui,
                area,
                &spaces[index],
                &surfaces[index],
                true,
                locale,
                palette,
                &mut actions,
            );
            return actions;
        }
        let viewports: Vec<(u32, u32)> = visible.iter().map(|i| spaces[*i].viewport).collect();
        let gap = density::PANEL_GAP;
        let distribution = self.prefs.settings().workspace.distribution;
        let mut placed: Vec<(usize, Rect)> = Vec::new();
        if workspace::use_mixed_with_groups(
            distribution,
            &viewports,
            !self.groups.current.is_empty(),
        ) {
            let (main, side) = workspace::mixed_partition(&viewports).unwrap_or_default();
            let side_vps: Vec<(u32, u32)> = side.iter().map(|i| viewports[*i]).collect();
            let default_side = workspace::side_fraction(&side_vps, area.size(), gap);
            let total = area.width() - gap;
            let fractions = self
                .view
                .fractions
                .entry("mixed".into())
                .or_insert_with(|| vec![1.0 - default_side, default_side])
                .clone();
            let (main_rect, side_rect) = workspace::mixed_regions(area, fractions[0], gap);
            let main_items: Vec<usize> = main.iter().map(|i| visible[*i]).collect();
            let side_items: Vec<usize> = side.iter().map(|i| visible[*i]).collect();
            placed.extend(self.region(
                ui,
                "mixed-main",
                main_rect,
                &main_items,
                spaces,
                locale,
                palette,
            ));
            placed.extend(self.region(
                ui,
                "mixed-side",
                side_rect,
                &side_items,
                spaces,
                locale,
                palette,
            ));
            let handle = Rect::from_min_max(
                pos2(main_rect.right(), area.top()),
                pos2(side_rect.left(), area.bottom()),
            );
            self.splitter(
                ui,
                handle,
                Split {
                    key: "mixed".into(),
                    index: 0,
                    count: 2,
                    total,
                    columns: true,
                    name: tr(locale, Key::SideSplitter),
                },
                palette,
            );
            for (index, rect) in placed {
                self.panel(
                    ctx,
                    ui,
                    rect,
                    &spaces[index],
                    &surfaces[index],
                    false,
                    locale,
                    palette,
                    &mut actions,
                );
            }
            return actions;
        }
        // Balanced grid; it scrolls locally only when rows would go under the minimum.
        let grid = workspace::best_grid(&viewports, area.size(), gap, workspace::GRID_MIN);
        let height =
            workspace::content_height(grid, area.height(), gap, workspace::SCROLL_ROW_HEIGHT);
        self.view.scrolls = height > area.height() + 0.5;
        if height > area.height() + 0.5 {
            egui::ScrollArea::vertical()
                .id_salt("workspace-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let (content, _) =
                        ui.allocate_exact_size(vec2(area.width() - 12.0, height), Sense::hover());
                    let placed = self.region(ui, "grid", content, visible, spaces, locale, palette);
                    for (index, rect) in placed {
                        self.panel(
                            ctx,
                            ui,
                            rect,
                            &spaces[index],
                            &surfaces[index],
                            false,
                            locale,
                            palette,
                            &mut actions,
                        );
                    }
                });
        } else {
            let placed = self.region(ui, "grid", area, visible, spaces, locale, palette);
            for (index, rect) in placed {
                self.panel(
                    ctx,
                    ui,
                    rect,
                    &spaces[index],
                    &surfaces[index],
                    false,
                    locale,
                    palette,
                    &mut actions,
                );
            }
        }
        actions
    }

    /// Lays out `items` as a balanced grid inside `rect` with row/column splitters.
    #[allow(clippy::too_many_arguments)]
    fn region(
        &mut self,
        ui: &mut Ui,
        prefix: &str,
        rect: Rect,
        items: &[usize],
        spaces: &[SpaceView],
        locale: Locale,
        palette: &theme::Theme,
    ) -> Vec<(usize, Rect)> {
        if items.is_empty() {
            return Vec::new();
        }
        let gap = density::PANEL_GAP;
        let viewports: Vec<(u32, u32)> = items.iter().map(|i| spaces[*i].viewport).collect();
        let grid = workspace::best_grid(&viewports, rect.size(), gap, workspace::GRID_MIN);
        let Grid { cols, rows } = grid;
        let col_key = format!("{prefix}:{cols}x{rows}:c");
        let row_key = format!("{prefix}:{cols}x{rows}:r");
        let col_f =
            workspace::fractions(self.view.fractions.get(&col_key).map(Vec::as_slice), cols);
        let row_f =
            workspace::fractions(self.view.fractions.get(&row_key).map(Vec::as_slice), rows);
        self.view.fractions.insert(col_key.clone(), col_f.clone());
        self.view.fractions.insert(row_key.clone(), row_f.clone());
        // A partial last row shares the whole width (no empty cell) with its own splitter.
        let tail = workspace::last_row_count(grid, items.len());
        let last_key = format!("{prefix}:{cols}x{rows}:l{tail}");
        let last_f =
            workspace::fractions(self.view.fractions.get(&last_key).map(Vec::as_slice), tail);
        let partial = tail < cols;
        if partial {
            self.view.fractions.insert(last_key.clone(), last_f.clone());
        }
        let cells = workspace::fill_cells(grid, items.len(), &col_f, &row_f, &last_f, rect, gap);
        // Column splitters span the full rows only.
        let full_bottom = if partial && rows > 1 {
            cells[cols * (rows - 1) - 1].bottom()
        } else {
            rect.bottom()
        };
        for (c, cell) in cells.iter().enumerate().take(cols.saturating_sub(1)) {
            if partial && rows == 1 {
                break;
            }
            let x = cell.right();
            let handle = Rect::from_min_max(pos2(x, rect.top()), pos2(x + gap, full_bottom));
            self.splitter(
                ui,
                handle,
                Split {
                    key: col_key.clone(),
                    index: c,
                    count: cols,
                    total: rect.width() - gap * (cols - 1) as f32,
                    columns: true,
                    name: tr(locale, Key::ColumnSplitter),
                },
                palette,
            );
        }
        for r in 0..rows.saturating_sub(1) {
            let y = cells[r * cols].bottom();
            let handle = Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + gap));
            self.splitter(
                ui,
                handle,
                Split {
                    key: row_key.clone(),
                    index: r,
                    count: rows,
                    total: rect.height() - gap * (rows - 1) as f32,
                    columns: false,
                    name: tr(locale, Key::RowSplitter),
                },
                palette,
            );
        }
        if partial {
            let start = cols * (rows - 1);
            for k in 0..tail.saturating_sub(1) {
                let cell = cells[start + k];
                let handle = Rect::from_min_max(
                    pos2(cell.right(), cell.top()),
                    pos2(cell.right() + gap, cell.bottom()),
                );
                self.splitter(
                    ui,
                    handle,
                    Split {
                        key: last_key.clone(),
                        index: k,
                        count: tail,
                        total: rect.width() - gap * (tail - 1) as f32,
                        columns: true,
                        name: tr(locale, Key::ColumnSplitter),
                    },
                    palette,
                );
            }
        }
        items.iter().copied().zip(cells).collect()
    }

    /// Draggable, keyboard-adjustable divider (arrow keys move it 16 px).
    fn splitter(&mut self, ui: &mut Ui, rect: Rect, split: Split<'_>, palette: &theme::Theme) {
        let id = ui.id().with(("splitter", &split.key, split.index));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let fractions = self
            .view
            .fractions
            .entry(split.key.clone())
            .or_insert_with(|| workspace::fractions(None, split.count));
        let value = fractions.get(split.index).copied().unwrap_or(0.5) as f64 * 100.0;
        response.widget_info(|| egui::WidgetInfo::slider(true, value.round(), split.name));
        let mut delta = if split.columns {
            response.drag_delta().x
        } else {
            response.drag_delta().y
        };
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        horizontal_arrows: split.columns,
                        vertical_arrows: !split.columns,
                        ..Default::default()
                    },
                )
            });
            let (less, more) = if split.columns {
                (egui::Key::ArrowLeft, egui::Key::ArrowRight)
            } else {
                (egui::Key::ArrowUp, egui::Key::ArrowDown)
            };
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, less) {
                    delta -= workspace::SPLITTER_STEP;
                }
                if i.consume_key(egui::Modifiers::NONE, more) {
                    delta += workspace::SPLITTER_STEP;
                }
            });
        }
        if delta != 0.0 {
            let min = SPLIT_MIN.min(split.total / split.count as f32 / 2.0);
            if workspace::drag_boundary(fractions, split.index, delta, split.total, min) {
                self.view.touched_splits.insert(split.key.clone());
            }
        }
        let active = response.hovered() || response.dragged() || response.has_focus();
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(if split.columns {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        }
        let painter = ui.painter();
        let center = rect.center();
        if active {
            let (a, b) = if split.columns {
                (
                    pos2(center.x, rect.top() + 4.0),
                    pos2(center.x, rect.bottom() - 4.0),
                )
            } else {
                (
                    pos2(rect.left() + 4.0, center.y),
                    pos2(rect.right() - 4.0, center.y),
                )
            };
            painter.line_segment([a, b], Stroke::new(2.0_f32, fill(palette.focus)));
        } else {
            // Grip: three dots in a 3:1 color, so the divider is not signalled by Borde alone.
            for k in [-6.0, 0.0, 6.0] {
                let p = if split.columns {
                    center + vec2(0.0, k)
                } else {
                    center + vec2(k, 0.0)
                };
                painter.circle_filled(p, 1.3, fill(palette.text_muted));
            }
        }
        response.on_hover_text(split.name);
    }

    /// Splitter of the space list width, at the left edge of the workspace.
    pub(crate) fn sidebar_splitter(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let id = ui.id().with("sidebar-splitter");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let name = tr(locale, Key::SidebarSplitter);
        let width = self.view.sidebar_width;
        response.widget_info(|| egui::WidgetInfo::slider(true, width as f64, name));
        let mut delta = response.drag_delta().x;
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    delta -= workspace::SPLITTER_STEP;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    delta += workspace::SPLITTER_STEP;
                }
            });
        }
        if delta != 0.0 {
            self.view.sidebar_width = (self.view.sidebar_width + delta)
                .clamp(density::SIDEBAR_MIN_WIDTH, density::SIDEBAR_MAX_WIDTH);
        }
        // Persist once the drag or key adjustment ends, not every frame.
        let saved = self.prefs.settings().workspace;
        let width = crate::settings::WorkspacePrefs::clamp_width(self.view.sidebar_width as f64);
        if !response.dragged() && saved.sidebar_width != width {
            let mut workspace = saved;
            workspace.sidebar_width = width;
            if let Err(e) = self.prefs.set_workspace(workspace) {
                eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
            }
        }
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if response.hovered() || response.dragged() || response.has_focus() {
            ui.painter().line_segment(
                [rect.center_top(), rect.center_bottom()],
                Stroke::new(2.0_f32, fill(palette.focus)),
            );
        }
        response.on_hover_text(name);
    }

    /// One observation panel (spec §7.1) at `rect`.
    #[allow(clippy::too_many_arguments)]
    fn panel(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        rect: Rect,
        space: &SpaceView,
        shared: &SharedSurface,
        focused: bool,
        locale: Locale,
        palette: &theme::Theme,
        actions: &mut ShellActions,
    ) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let selected = self.view.selected.as_deref() == Some(space.id.as_str());
        let radius = egui::CornerRadius::same(theme::RADIUS_OBSERVATION_PANEL);
        let base = ui.id().with(("panel", &space.id));
        // Background first, so the row controls drawn later take the pointer.
        let body = ui.interact(rect, base, Sense::click());
        // No tooltip over the page (it would cover it); the hint is the accessible name.
        let name = tr_n(
            locale,
            Key::PanelTooltip,
            observe::accessible_name(&space.title, space.state, &space.id, locale),
        );
        body.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, &name)
        });
        // Spec 044-A: an armed eyedropper takes the click (see `eyedropper_probe`).
        if body.clicked() && !self.brands.armed() {
            actions.select = Some(space.id.clone());
        }
        self.view.placed.push((space.id.clone(), rect));
        ui.painter()
            .rect_filled(rect, radius, fill(palette.surface));

        let inner = rect.shrink(1.0);
        let title_row =
            Rect::from_min_size(inner.min, vec2(inner.width(), density::PANEL_TITLE_HEIGHT));
        let url_row = Rect::from_min_size(
            title_row.left_bottom(),
            vec2(inner.width(), density::PANEL_URL_HEIGHT),
        );
        let footer = Rect::from_min_max(
            pos2(inner.left(), inner.bottom() - density::PANEL_FOOTER_HEIGHT),
            inner.max,
        );
        let surface = Rect::from_min_max(url_row.left_bottom(), footer.right_top());

        // Spec 053 (H07): the handoff strip takes a band above the page (never covering
        // it: the person must reach the whole page), in the frame's own styling.
        let band = self.paint_handoff(ui, surface, &space.id, locale, palette);
        let surface = Rect::from_min_max(
            pos2(surface.left(), (surface.top() + band).min(surface.bottom())),
            surface.max,
        );
        let band = still_band(ui, surface, space, locale, palette);
        let surface = Rect::from_min_max(
            pos2(surface.left(), (surface.top() + band).min(surface.bottom())),
            surface.max,
        );
        let scale = self.panel_surface(ctx, ui, surface, space, shared, locale, palette);
        self.paint_handoff_notice(ui, surface, &space.id, locale, palette);
        self.identity_row(
            ui, title_row, space, focused, base, locale, palette, actions,
        );
        url_line(ui, url_row, space, base, locale, palette);
        footer_line(ui, footer, space, scale, locale, palette);

        match scale {
            Some(scale) => {
                self.view.scales.insert(space.id.clone(), scale);
            }
            None => {
                self.view.scales.remove(&space.id);
            }
        }
        let (width, color) = if selected {
            (2.0_f32, fill(palette.focus))
        } else {
            (1.0_f32, fill(palette.border))
        };
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(width, color),
            egui::StrokeKind::Inside,
        );
        // Keyboard focus of the panel itself: 2 px ring outside, 2 px offset (spec §14).
        if body.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                egui::CornerRadius::same(theme::RADIUS_OBSERVATION_PANEL + 2),
                Stroke::new(2.0_f32, fill(palette.focus)),
                egui::StrokeKind::Outside,
            );
        }
    }

    /// Page surface: fitted (letterboxed) or 1:1 with local scrolling. Returns the scale.
    #[allow(clippy::too_many_arguments)]
    fn panel_surface(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        surface: Rect,
        space: &SpaceView,
        shared: &SharedSurface,
        locale: Locale,
        palette: &theme::Theme,
    ) -> Option<f32> {
        ui.painter()
            .rect_filled(surface, 0.0, fill(palette.letterbox));
        if !space.has_frame {
            let text = space
                .error
                .clone()
                .or_else(|| observe::still_text(locale, space.engine, space.live, false))
                .unwrap_or_else(|| tr(locale, Key::NoFrame).to_owned());
            let color = if space.error.is_some() {
                palette.danger
            } else {
                palette.text_muted
            };
            let galley = ui.painter().layout(
                text,
                FontId::new(12.0, family(FAMILY_REGULAR)),
                fill(color),
                (surface.width() - 24.0).max(40.0),
            );
            ui.painter()
                .galley(surface.center() - galley.size() / 2.0, galley, fill(color));
            return None;
        }
        let viewport = space.viewport;
        match self.view.zoom {
            Zoom::Fit => {
                let scale = workspace::fit_scale(viewport, surface.size(), false);
                let image = workspace::letterbox(surface, viewport, scale);
                // Spec 010: only drawn spaces upload a texture.
                if ui.is_rect_visible(image) {
                    let texture = self.sync_texture(ctx, &*shared.lock().unwrap());
                    // OSR frames are transparent where the page paints no background;
                    // Chromium's default canvas is white, so the page keeps its colors
                    // instead of showing the letterbox through.
                    ui.painter()
                        .with_clip_rect(surface)
                        .rect_filled(image, 0.0, Color32::WHITE);
                    ui.painter().with_clip_rect(surface).image(
                        texture,
                        image,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    self.eyedropper_probe(ui, image.intersect(surface), image, shared);
                    // Spec 054: over the page, under the agent cursor; window only.
                    self.paint_glow(ui, image.intersect(surface), &space.id);
                    // Spec 053: while the person holds a handoff, the pointer is theirs.
                    if let Some(cursor) = space.cursor.filter(|_| !self.handoff_taken(&space.id)) {
                        crate::paint_agent_cursor(
                            ui,
                            image,
                            cursor,
                            viewport.0,
                            viewport.1,
                            palette,
                            tr(locale, Key::AgentCursor),
                        );
                    }
                    // Spec 042-B: the person's input while the manual control is on.
                    if space.live {
                        self.manual_control_surface(
                            ui,
                            image.intersect(surface),
                            &space.id,
                            viewport,
                            locale,
                            palette,
                        );
                    }
                }
                Some(scale)
            }
            Zoom::Actual => {
                let size = vec2(viewport.0 as f32, viewport.1 as f32);
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(surface));
                child.set_clip_rect(surface.intersect(ui.clip_rect()));
                egui::ScrollArea::both()
                    .id_salt(("actual", &space.id))
                    .auto_shrink([false, false])
                    .show(&mut child, |ui| {
                        let (image, _) = ui.allocate_exact_size(size, Sense::hover());
                        if ui.is_rect_visible(image) {
                            let texture = self.sync_texture(ctx, &*shared.lock().unwrap());
                            ui.painter().rect_filled(image, 0.0, Color32::WHITE);
                            ui.painter().image(
                                texture,
                                image,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            self.eyedropper_probe(ui, image, image, shared);
                            // Spec 054: the visible part of the page (clip of the scroll view).
                            self.paint_glow(ui, image, &space.id);
                            if let Some(cursor) = space.cursor {
                                crate::paint_agent_cursor(
                                    ui,
                                    image,
                                    cursor,
                                    viewport.0,
                                    viewport.1,
                                    palette,
                                    tr(locale, Key::AgentCursor),
                                );
                            }
                        }
                    });
                Some(1.0)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn identity_row(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        space: &SpaceView,
        focused: bool,
        base: egui::Id,
        locale: Locale,
        palette: &theme::Theme,
        actions: &mut ShellActions,
    ) {
        // Double-click on the row toggles focus; a click selects.
        let header = ui.interact(row, base.with("header"), Sense::click());
        if header.double_clicked() {
            if focused {
                actions.restore = true;
            } else {
                actions.focus = Some(space.id.clone());
            }
        } else if header.clicked() {
            actions.select = Some(space.id.clone());
        }
        let mid = row.center().y;
        let button = density::ICON_TARGET;
        let menu_rect = Rect::from_center_size(
            pos2(row.right() - 6.0 - button / 2.0, mid),
            Vec2::splat(button),
        );
        let focus_rect = menu_rect.translate(vec2(-(button + 4.0), 0.0));
        let console_rect = focus_rect.translate(vec2(-(button + 4.0), 0.0));
        let ink = fill(palette.text);
        let hover = fill(palette.surface_muted);
        let focus_color = fill(palette.focus);
        let (icon, tip) = if focused {
            (Icon::Restore, tr(locale, Key::RestoreTooltip).to_owned())
        } else {
            (Icon::Focus, tr_n(locale, Key::FocusSpace, &space.title))
        };
        if icon_button(
            ui,
            focus_rect,
            base.with("focus"),
            icon,
            &tip,
            ink,
            hover,
            focus_color,
        )
        .clicked()
        {
            if focused {
                actions.restore = true;
            } else {
                actions.focus = Some(space.id.clone());
            }
        }
        // Console: selects this space and opens the shared inspector on it (spec §10).
        if icon_button(
            ui,
            console_rect,
            base.with("console"),
            Icon::Console,
            &tr_n(locale, Key::OpenConsole, &space.title),
            ink,
            hover,
            focus_color,
        )
        .clicked()
        {
            actions.console = Some(space.id.clone());
        }
        let menu_tip = tr_n(locale, Key::SpaceMenu, &space.title);
        let menu_button = icon_button(
            ui,
            menu_rect,
            base.with("menu"),
            Icon::Dots,
            &menu_tip,
            ink,
            hover,
            focus_color,
        );
        // Spec 015: the `ui.view` `menu` test hook opens/closes it like a click would. The
        // menu stays open after a Canopy toggle so its result or error shows in place.
        let set = if menu_button.clicked() {
            Some(egui::SetOpenCommand::Toggle)
        } else if self
            .view
            .menu_request
            .as_ref()
            .is_some_and(|(id, _)| *id == space.id)
        {
            self.view
                .menu_request
                .take()
                .map(|(_, open)| egui::SetOpenCommand::Bool(open))
        } else {
            None
        };
        let canopy_error = self.canopy_error_for(&space.id);
        let credentials_error = self.credentials_policy_error(&space.id);
        let offset = self.clock_offset;
        let sessions = &mut self.sessions;
        let shown = egui::Popup::menu(&menu_button)
            .open_memory(set)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(340.0)
            .show(|ui| {
                // Long sections (Canopy + Sesión) scroll inside the window.
                // Area sizes start from egui's default (400 px): ask for the room left
                // below the button so the whole menu shows when the window is tall enough.
                let room =
                    (ui.ctx().content_rect().bottom() - ui.max_rect().top() - 24.0).max(240.0);
                egui::ScrollArea::vertical()
                    .max_height(room)
                    .min_scrolled_height(room)
                    .show(ui, |ui| {
                        space_menu(
                            ui,
                            space,
                            canopy_error.as_deref(),
                            credentials_error.as_deref(),
                            sessions,
                            offset,
                            locale,
                            palette,
                        )
                    })
                    .inner
            });
        if let Some(shown) = shown {
            self.view.menu_open = Some((space.id.clone(), shown.response.rect));
            let (canopy, session, supervision) = shown.inner;
            if let Some(menu) = supervision {
                actions.supervision = Some((space.id.clone(), menu));
            }
            if let Some(action) = canopy {
                actions.canopy = Some((space.id.clone(), action));
            }
            if session.is_some() {
                actions.session = session;
            }
        }

        let color = state_color(&space.phase, palette);
        crate::shell::paint_favicon(
            ui.painter(),
            Rect::from_center_size(pos2(row.left() + 17.0, mid), vec2(16.0, 16.0)),
            space.favicon,
            palette,
        );
        let painter = ui.painter();
        let state = painter.layout_no_wrap(
            tr(locale, space.state).to_owned(),
            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
            color,
        );
        let recording = space.recording.then(|| {
            painter.layout_no_wrap(
                tr(locale, Key::Recording).to_owned(),
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                fill(palette.danger),
            )
        });
        let mut right_limit = console_rect.left() - 8.0;
        // Spec 015: Canopy chip before the buttons, only while a layer draws something.
        // A narrow panel keeps the glyph; the layer list stays in the tooltip/name.
        if let Some(indicator) = crate::canopy_ui::indicator(locale, &space.canopy) {
            let full = crate::canopy_ui::chip_width(ui, &indicator.label);
            let compact = right_limit - (row.left() + 34.0) - full < 120.0;
            let shown = if compact {
                crate::canopy_ui::CanopyIndicator {
                    label: String::new(),
                    tooltip: indicator.tooltip.clone(),
                }
            } else {
                indicator
            };
            let chip = crate::canopy_ui::paint_chip(
                ui,
                base.with("canopy-chip"),
                right_limit,
                mid,
                &shown,
                palette,
            );
            right_limit = chip.left() - 8.0;
        }
        // Spec 043-A: review group member (preset) and the «Conductor» marker.
        if let Some(badge) =
            crate::group_model::member_badge(locale, &space.id, &self.groups.current)
        {
            let full = crate::group_ui::badge_width(ui, &badge, locale);
            let compact = right_limit - (row.left() + 34.0) - full < 120.0;
            let chip = crate::group_ui::paint_member_badge(
                ui,
                base.with("group-chip"),
                pos2(right_limit, mid),
                &badge,
                compact,
                locale,
                palette,
            );
            right_limit = chip.left() - 8.0;
        }
        // Spec 026: «Red simulada» while an agent intercepts this space's network.
        if let Some(badge) = crate::network_ui::badge(locale, &space.routes) {
            let full = crate::network_ui::badge_width(ui, &badge.label);
            let compact = right_limit - (row.left() + 34.0) - full < 120.0;
            let shown = crate::network_ui::NetworkBadge {
                label: if compact { String::new() } else { badge.label },
                tooltip: badge.tooltip,
            };
            let chip = crate::network_ui::paint_badge(
                ui,
                base.with("network-chip"),
                right_limit,
                mid,
                &shown,
                palette,
            );
            right_limit = chip.left() - 8.0;
        }
        // Spec 042-B: who changed the space last (self-reported name, no authority) and
        // the QA profile it runs on.
        for (index, (label, tooltip, glyph, stopped)) in [
            space.actor.as_ref().map(|a| {
                (
                    a.label.clone(),
                    a.tooltip.clone(),
                    crate::supervision_ui::ChipGlyph::Agent(a.kind),
                    a.stopped,
                )
            }),
            space.profile.as_ref().map(|p| {
                (
                    p.clone(),
                    tr_n(locale, Key::ProfileChip, p),
                    crate::supervision_ui::ChipGlyph::Profile,
                    false,
                )
            }),
        ]
        .into_iter()
        .flatten()
        .enumerate()
        {
            let full = crate::supervision_ui::chip_width(ui, &label);
            let compact = right_limit - (row.left() + 34.0) - full < 120.0;
            let response = crate::supervision_ui::paint_chip(
                ui,
                base.with(("supervision-chip", index)),
                right_limit,
                mid,
                if compact { "" } else { &label },
                &tooltip,
                glyph,
                stopped,
                palette,
            );
            right_limit = response.rect.left() - 8.0;
        }
        // Spec 018: session chip (connected imports); click opens the "…" menu.
        if let Some(chip) =
            crate::session_model::chip(locale, &space.cookie_sessions, &self.sessions.picker)
        {
            let full = crate::session_ui::chip_width(ui, &chip.label);
            let compact = right_limit - (row.left() + 34.0) - full < 120.0;
            let shown = if compact {
                crate::session_model::SessionChip {
                    label: String::new(),
                    tooltip: chip.tooltip.clone(),
                }
            } else {
                chip
            };
            let response = crate::session_ui::paint_chip(
                ui,
                base.with("session-chip"),
                right_limit,
                mid,
                &shown,
                palette,
            );
            if response.clicked() {
                self.view.menu_request = Some((space.id.clone(), true));
            }
            right_limit = response.rect.left() - 8.0;
        }
        // Spec 052 (C13): «Sesión: <name>» after a sign-in with a stored credential.
        if let Some(chip) = self.credentials_chip(space, locale) {
            let full = crate::session_ui::chip_width(ui, &chip.label);
            let compact = right_limit - (row.left() + 34.0) - full < 120.0;
            let shown = crate::session_model::SessionChip {
                label: if compact { String::new() } else { chip.label },
                tooltip: chip.tooltip,
            };
            let response = crate::session_ui::paint_chip(
                ui,
                base.with("credential-chip"),
                right_limit,
                mid,
                &shown,
                palette,
            );
            if response.clicked() {
                self.view.menu_request = Some((space.id.clone(), true));
            }
            right_limit = response.rect.left() - 8.0;
        }
        // State = icon + label, after the title.
        let mut extra = 16.0 + state.size().x + 10.0;
        if let Some(r) = &recording {
            extra += r.size().x + 22.0;
        }
        let title_x = row.left() + 34.0;
        // Narrow panel: the title wins; the state stays as icon, tooltip and accessible name.
        let show_state = right_limit - title_x - extra >= 72.0;
        if !show_state {
            // Recording always keeps its text (brand rule).
            extra = 16.0 + recording.as_ref().map_or(0.0, |r| r.size().x + 22.0);
        }
        let title_w = (right_limit - title_x - extra).max(40.0);
        let title = elided(
            ui,
            &space.title,
            FontId::new(14.0, family(FAMILY_SEMIBOLD)),
            fill(palette.text),
            title_w,
        );
        let mut x = title_x;
        let painter = ui
            .painter()
            .with_clip_rect(Rect::from_min_max(row.min, pos2(right_limit, row.bottom())));
        painter.galley(
            pos2(x, mid - title.size().y / 2.0),
            title.clone(),
            fill(palette.text),
        );
        x += title.size().x + 10.0;
        crate::paint_status_icon(
            &painter,
            Rect::from_center_size(pos2(x + 6.0, mid), vec2(12.0, 12.0)),
            &icon_phase(space),
            color,
        );
        x += 16.0;
        if show_state {
            painter.galley(pos2(x, mid - state.size().y / 2.0), state.clone(), color);
            x += state.size().x + 12.0;
        }
        if let Some(r) = recording {
            painter.circle_filled(pos2(x + 4.0, mid), 4.0, fill(palette.danger));
            painter.galley(
                pos2(x + 12.0, mid - r.size().y / 2.0),
                r,
                fill(palette.danger),
            );
        }
        let mut tooltip = observe::accessible_name(&space.title, space.state, &space.id, locale);
        if let Some(agent) = &space.agent {
            tooltip.push('\n');
            tooltip.push_str(&tr_n(locale, Key::AgentTooltip, agent));
        }
        header.on_hover_text(tooltip);
    }
}

/// URL row: read-only, copyable on click; no lock icon because the engine does not report
/// the security state (spec §7.1). Errors follow the URL in the danger color.
/// Spec 056 (M04): above the last capture of a page that is not live. Returns its height.
fn still_band(
    ui: &Ui,
    surface: Rect,
    space: &SpaceView,
    locale: Locale,
    palette: &theme::Theme,
) -> f32 {
    let Some(text) = observe::still_text(locale, space.engine, space.live, true) else {
        return 0.0;
    };
    let height = 22.0;
    if !space.has_frame || surface.height() < 3.0 * height {
        return 0.0;
    }
    let band = Rect::from_min_size(surface.min, vec2(surface.width(), height));
    ui.painter()
        .rect_filled(band, 0.0, fill(palette.surface_muted));
    let ink = fill(palette.text);
    let font = FontId::new(12.0, family(FAMILY_SEMIBOLD));
    let galley = elided(ui, &text, font, ink, band.width() - 20.0);
    let at = pos2(band.left() + 10.0, band.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
    height
}

fn url_line(
    ui: &mut Ui,
    row: Rect,
    space: &SpaceView,
    base: egui::Id,
    locale: Locale,
    palette: &theme::Theme,
) {
    let field = row.shrink2(vec2(6.0, 2.0));
    let response = ui.interact(
        field,
        base.with("url"),
        if space.url.is_empty() {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    let painter = ui.painter();
    painter.rect_filled(
        field,
        egui::CornerRadius::same(4),
        fill(palette.surface_muted),
    );
    let font = FontId::new(12.0, FontFamily::Monospace);
    // Security icon (and "No seguro" label) before the URL, only with real facts.
    let mut text_left = field.left() + 8.0;
    let mut security_tip = None;
    if let Some((icon, tip, label)) = observe::security_badge(space.security) {
        let color = match icon {
            SecurityIcon::Warning => fill(palette.warning),
            SecurityIcon::Unlocked => fill(palette.danger),
            _ => fill(palette.text_muted),
        };
        let icon_rect =
            Rect::from_center_size(pos2(text_left + 6.0, field.center().y), vec2(12.0, 12.0));
        paint_security(painter, icon_rect, icon, color);
        text_left += 16.0;
        if let Some(label) = label {
            let galley = painter.layout_no_wrap(
                tr(locale, label).to_owned(),
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                color,
            );
            painter.galley(
                pos2(text_left, field.center().y - galley.size().y / 2.0),
                galley.clone(),
                color,
            );
            text_left += galley.size().x + 8.0;
        }
        let name = match label {
            Some(label) => format!("{}. {}", tr(locale, label), tr(locale, tip)),
            None => tr(locale, tip).to_owned(),
        };
        let badge = Rect::from_min_max(
            pos2(field.left(), field.top()),
            pos2(text_left, field.bottom()),
        );
        let response = ui.interact(badge, base.with("security"), Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
        security_tip = Some(name.clone());
        response.on_hover_text(name);
    }
    let painter = ui.painter();
    let width = field.right() - text_left - 8.0;
    let mut job = egui::text::LayoutJob::default();
    let url = if space.url.is_empty() {
        tr(locale, Key::NoUrl)
    } else {
        space.url.as_str()
    };
    job.append(
        url,
        0.0,
        egui::TextFormat::simple(font.clone(), fill(palette.text_muted)),
    );
    if let Some(error) = &space.error {
        job.append(
            &format!(" — {error}"),
            0.0,
            egui::TextFormat::simple(font, fill(palette.danger)),
        );
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(8.0));
    let galley = painter.layout_job(job);
    painter.galley(
        pos2(text_left, field.center().y - galley.size().y / 2.0),
        galley,
        fill(palette.text_muted),
    );
    if !space.url.is_empty() {
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &space.url));
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
        }
        focus_ring(ui, &response, fill(palette.focus));
        let mut tooltip = format!("{}\n{}", space.url, tr(locale, Key::CopyUrlTooltip));
        if let Some(error) = &space.error {
            tooltip = format!("{}\n{error}", tooltip);
        }
        if let Some(tip) = &security_tip {
            tooltip = format!("{tip}\n{tooltip}");
        }
        if response.clicked() {
            ui.ctx().copy_text(space.url.clone());
        }
        response.on_hover_text(tooltip);
    }
}

/// Technical footer: memory (scope-labelled), real viewport and local scale.
fn footer_line(
    ui: &mut Ui,
    row: Rect,
    space: &SpaceView,
    scale: Option<f32>,
    locale: Locale,
    palette: &theme::Theme,
) {
    let narrow = row.width() < NARROW_PANEL;
    let memory = (!narrow).then_some(space.memory_label.as_str());
    let text = observe::footer_text(
        locale,
        space.name_engine.then_some(space.engine),
        memory,
        space.viewport,
        scale.map(workspace::percent),
    );
    let kind = match space.kind {
        ViewportKind::Desktop => None,
        ViewportKind::MobileViewport => Some((Key::ViewportMobile, Key::ViewportMobileTooltip)),
        ViewportKind::MobileEmulation => Some((Key::EmulationMobile, Key::EmulationMobileTooltip)),
    };
    let painter = ui.painter();
    let kind_galley = kind.map(|(label, _)| {
        painter.layout_no_wrap(
            tr(locale, label).to_owned(),
            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
            fill(palette.info),
        )
    });
    let kind_w = kind_galley.as_ref().map_or(0.0, |g| g.size().x + 12.0);
    let galley = elided(
        ui,
        &text,
        FontId::new(12.0, FontFamily::Monospace),
        fill(palette.text_muted),
        row.width() - 20.0 - kind_w,
    );
    let painter = ui.painter();
    painter.galley(
        pos2(row.left() + 10.0, row.center().y - galley.size().y / 2.0),
        galley,
        fill(palette.text_muted),
    );
    let response = ui.interact(row, ui.id().with(("footer", &space.id)), Sense::hover());
    if let Some(g) = kind_galley {
        ui.painter().galley(
            pos2(
                row.right() - 10.0 - g.size().x,
                row.center().y - g.size().y / 2.0,
            ),
            g,
            fill(palette.info),
        );
    }
    let mut tooltip = format!(
        "{}: {}\n{}",
        tr(locale, Key::MemoryHeading),
        space.memory_label,
        space.memory_tooltip
    );
    if let Some((_, tip)) = kind {
        tooltip = format!("{}\n\n{}", tr(locale, tip), tooltip);
    }
    response.on_hover_text(tooltip);
}

/// Panel menu: full identity, copy actions, browser viewport (separate from "Vista") and
/// memory details. Nothing here acts on the browser.
#[allow(clippy::too_many_arguments)] // one call site; the menu's sections
fn space_menu(
    ui: &mut Ui,
    space: &SpaceView,
    canopy_error: Option<&str>,
    credentials_error: Option<&str>,
    sessions: &mut crate::session_ui::SessionUi,
    offset: i64,
    locale: Locale,
    palette: &theme::Theme,
) -> (
    Option<crate::canopy_ui::CanopyAction>,
    Option<crate::session_ui::SessionAction>,
    Option<crate::supervision_ui::MenuAction>,
) {
    let muted = fill(palette.text_muted);
    let mut supervision = None;
    ui.label(RichText::new(&space.title).family(family(FAMILY_SEMIBOLD)));
    ui.label(
        RichText::new(tr_n(locale, Key::SpaceIdLabel, &space.id))
            .size(12.0)
            .family(FontFamily::Monospace)
            .color(muted),
    );
    if let Some(agent) = &space.agent {
        ui.label(
            RichText::new(tr_n(locale, Key::AgentTooltip, agent))
                .size(12.0)
                .color(muted),
        );
    }
    ui.separator();
    if ui.button(tr(locale, Key::CopyId)).clicked() {
        ui.ctx().copy_text(space.id.clone());
        ui.close();
    }
    if !space.url.is_empty() && ui.button(tr(locale, Key::CopyUrl)).clicked() {
        ui.ctx().copy_text(space.url.clone());
        ui.close();
    }
    // Spec 042-B: the person's own input (to sign in on a QA profile) and closing.
    ui.separator();
    if let Some(profile) = &space.profile {
        ui.label(
            RichText::new(tr_n(locale, Key::ProfileChip, profile))
                .size(12.0)
                .color(muted),
        );
    }
    if !space.live {
        if ui.button(tr(locale, Key::MenuCloseSpace)).clicked() {
            supervision = Some(crate::supervision_ui::MenuAction::Close);
            ui.close();
        }
        ui.separator();
        ui.label(
            RichText::new(tr_n(locale, Key::EngineMenuNote, space.engine))
                .size(12.0)
                .color(muted),
        );
        return (None, None, supervision);
    }
    let control = if space.manual {
        Key::MenuManualControlOff
    } else {
        Key::MenuManualControl
    };
    if ui
        .button(tr(locale, control))
        .on_hover_text(tr(locale, Key::MenuManualControlHint))
        .clicked()
    {
        supervision = Some(crate::supervision_ui::MenuAction::ToggleControl);
        ui.close();
    }
    if ui.button(tr(locale, Key::MenuCloseSpace)).clicked() {
        supervision = Some(crate::supervision_ui::MenuAction::Close);
        ui.close();
    }
    // Spec 052 (C10): only the person allows signing in with stored credentials here.
    ui.separator();
    if space.credentials_allowed {
        ui.label(
            RichText::new(crate::credentials_i18n::tr_cred(
                locale,
                crate::credentials_i18n::CredKey::MenuAllowed,
            ))
            .size(12.0)
            .color(muted),
        );
    }
    let (label, allow) = crate::credentials_model::menu_toggle(locale, space.credentials_allowed);
    if ui
        .button(label)
        .on_hover_text(crate::credentials_i18n::tr_cred(
            locale,
            crate::credentials_i18n::CredKey::MenuHint,
        ))
        .clicked()
    {
        supervision = Some(crate::supervision_ui::MenuAction::Credentials(allow));
        ui.close();
    }
    if let Some(error) = credentials_error {
        crate::session_ui::warning_line(ui, error, palette);
    }
    // Spec 018: imported browser sessions of this space (through the engine, `source:"ui"`).
    ui.separator();
    let session = crate::session_ui::menu_section(
        ui,
        &space.id,
        &space.cookie_sessions,
        sessions,
        offset,
        locale,
        palette,
    );
    ui.separator();
    ui.label(
        RichText::new(format!(
            "{}: {} × {}",
            tr(locale, Key::BrowserViewport),
            space.viewport.0,
            space.viewport.1
        ))
        .family(family(FAMILY_SEMIBOLD)),
    );
    ui.label(
        RichText::new(tr(locale, Key::BrowserViewportNote))
            .size(12.0)
            .color(muted),
    );
    ui.separator();
    ui.label(
        RichText::new(format!(
            "{}: {}",
            tr(locale, Key::MemoryHeading),
            space.memory_label
        ))
        .family(family(FAMILY_SEMIBOLD)),
    );
    ui.label(RichText::new(&space.memory_tooltip).size(12.0).color(muted));
    // Spec 015: Canopy layers of this space (through the engine, `source:"ui"`).
    ui.separator();
    let canopy = crate::canopy_ui::menu_section(ui, &space.canopy, canopy_error, locale, palette);
    (canopy, session, supervision)
}

/// Security icons of the URL row, 12 × 12, stroked in the given brand role.
fn paint_security(painter: &egui::Painter, rect: Rect, icon: SecurityIcon, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    let c = rect.center();
    match icon {
        SecurityIcon::Lock | SecurityIcon::Unlocked => {
            let body = Rect::from_center_size(c + vec2(0.0, 2.0), vec2(9.0, 6.5));
            painter.rect_filled(body, 1.5, color);
            // Shackle: closed sits on the body; open is lifted to the right.
            let (left, right) = if icon == SecurityIcon::Lock {
                (body.left() + 2.0, body.right() - 2.0)
            } else {
                (body.left() + 4.5, body.right() + 1.5)
            };
            let top = body.top() - 4.5;
            let lift = if icon == SecurityIcon::Lock { 0.0 } else { 1.5 };
            painter.line_segment(
                [pos2(left, body.top() - lift), pos2(left, top + 1.5)],
                stroke,
            );
            painter.line_segment(
                [pos2(right, body.top() - lift * 2.0), pos2(right, top + 1.5)],
                stroke,
            );
            painter.line_segment([pos2(left, top + 1.5), pos2(left + 1.2, top)], stroke);
            painter.line_segment([pos2(right, top + 1.5), pos2(right - 1.2, top)], stroke);
            painter.line_segment([pos2(left + 1.2, top), pos2(right - 1.2, top)], stroke);
        }
        SecurityIcon::Warning => {
            let points = vec![c + vec2(0.0, -5.5), c + vec2(6.0, 5.0), c + vec2(-6.0, 5.0)];
            painter.add(egui::Shape::closed_line(points, stroke));
            painter.line_segment([c + vec2(0.0, -2.0), c + vec2(0.0, 1.5)], stroke);
            painter.circle_filled(c + vec2(0.0, 3.4), 0.9, color);
        }
        SecurityIcon::Local => {
            let screen = Rect::from_center_size(c + vec2(0.0, -1.0), vec2(10.0, 7.0));
            painter.rect_stroke(screen, 1.0, stroke, egui::StrokeKind::Middle);
            painter.line_segment([c + vec2(-6.0, 4.5), c + vec2(6.0, 4.5)], stroke);
        }
        SecurityIcon::Neutral => {
            painter.circle_stroke(c, 5.5, stroke);
            painter.line_segment([c + vec2(0.0, -0.5), c + vec2(0.0, 3.0)], stroke);
            painter.circle_filled(c + vec2(0.0, -2.8), 0.9, color);
        }
    }
}
