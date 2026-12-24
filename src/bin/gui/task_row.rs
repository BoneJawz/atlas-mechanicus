use super::{status_name, DisplayProperties};
use atlas_mechanicus::atlas_core::domain::{Task, TaskStatus};
use eframe::egui::{self, Color32, FontId, Rect, Sense, Ui};

pub(super) struct TaskRowResponse {
    pub completion: Option<bool>,
    pub edit: bool,
    pub delete: bool,
}

/// Four cells share one full-width row. Text wraps within its own cell;
/// controls are centered vertically after the text determines the row height.
pub(super) fn show(
    ui: &mut Ui,
    task: &Task,
    properties: &DisplayProperties,
    association_name: Option<&str>,
    project_name: Option<&str>,
    ink: Color32,
    muted: Color32,
) -> TaskRowResponse {
    const CHECKBOX_WIDTH: f32 = 22.0;
    const EDIT_WIDTH: f32 = 44.0;
    const DELETE_WIDTH: f32 = 60.0;
    const GAP: f32 = 8.0;
    const SCROLLBAR_CLEARANCE: f32 = 24.0;
    const PADDING: f32 = 6.0;
    const LINE_GAP: f32 = 3.0;

    let width = ui.available_width();
    let text_width =
        (width - CHECKBOX_WIDTH - EDIT_WIDTH - DELETE_WIDTH - 3.0 * GAP - SCROLLBAR_CLEARANCE)
            .max(1.0);
    let mut checked = task.status() == TaskStatus::Completed;
    let mut lines = vec![(
        task.title().to_owned(),
        14.0,
        if checked { muted } else { ink },
    )];
    if properties.description {
        if let Some(description) = task.description() {
            lines.push((description.to_owned(), 12.0, muted));
        }
    }
    if properties.deadline {
        if let Some(deadline) = task.deadline() {
            lines.push((format!("Due {}", deadline.due_date()), 11.0, muted));
        }
    }
    if properties.estimate {
        if let Some(estimate) = task.estimated_duration() {
            lines.push((
                format!("Estimate: {:.1} h", estimate.as_secs_f64() / 3600.0),
                11.0,
                muted,
            ));
        }
    }
    if properties.importance {
        lines.push((
            format!("Importance: {} / 5", task.importance().value()),
            11.0,
            muted,
        ));
    }
    if properties.status {
        lines.push((
            format!("Status: {}", status_name(task.status())),
            11.0,
            muted,
        ));
    }
    if properties.association {
        if let Some(name) = association_name {
            lines.push((format!("Association: {name}"), 11.0, muted));
        }
    }

    let text: Vec<_> = lines
        .into_iter()
        .chain(if properties.project {
            project_name.map(|name| (format!("Project: {name}"), 11.0, muted))
        } else {
            None
        })
        .map(|(text, size, color)| {
            ui.painter()
                .layout(text, FontId::proportional(size), color, text_width)
        })
        .collect();
    let text_height = text.iter().map(|line| line.size().y).sum::<f32>()
        + LINE_GAP * text.len().saturating_sub(1) as f32;
    let height = text_height.max(ui.spacing().interact_size.y) + 2.0 * PADDING;
    let (row, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let text_left = row.left() + CHECKBOX_WIDTH + GAP;
    let mut y = row.top() + PADDING;
    // Use the same measured text for painting, so wrapping and row height agree.
    for line in text {
        let line_height = line.size().y;
        ui.painter().galley(egui::pos2(text_left, y), line, ink);
        y += line_height + LINE_GAP;
    }
    let delete_right = row.right() - SCROLLBAR_CLEARANCE;
    let edit_right = delete_right - DELETE_WIDTH - GAP;
    let control_height = ui.spacing().interact_size.y;
    let control_rect = |left: f32, cell_width: f32| {
        Rect::from_center_size(
            egui::pos2(left + cell_width / 2.0, row.center().y),
            egui::vec2(cell_width, control_height),
        )
    };
    // Each task gets stable widget IDs as rows wrap, disappear, or change height.
    ui.push_id(task.id().as_uuid(), |ui| {
        let completion = ui
            .put(
                control_rect(row.left(), CHECKBOX_WIDTH),
                egui::Checkbox::without_text(&mut checked),
            )
            .changed()
            .then_some(checked);
        let edit = ui
            .put(
                control_rect(edit_right - EDIT_WIDTH, EDIT_WIDTH),
                egui::Button::new("Edit"),
            )
            .clicked();
        let delete = ui
            .put(
                control_rect(delete_right - DELETE_WIDTH, DELETE_WIDTH),
                egui::Button::new("Delete"),
            )
            .clicked();
        TaskRowResponse {
            completion,
            edit,
            delete,
        }
    })
    .inner
}
