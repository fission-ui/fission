use crate::stack::{HStack, VStack};
use crate::Icon;
use fission_core::ui::{
    Button, ButtonVariant, Checkbox, Container, Row, Scroll, SemanticsRegion, Text, Widget,
};
use fission_core::{ActionEnvelope, WidgetId};
use fission_icons::material;
use fission_ir::op::{AlignItems, Length};
use fission_ir::Role;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Declarative description of one data-table column.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TableColumn {
    /// Stable application identifier for sorting and column-specific behavior.
    pub id: String,
    /// Header label.
    pub title: String,
    /// Logical width allocated to each cell in the column.
    pub width: f32,
    /// Whether the header should expose sorting affordance.
    pub sortable: bool,
    /// Action dispatched when this column's header is activated.
    ///
    /// A sortable column with no action renders its affordance disabled rather
    /// than showing a control that does nothing when pressed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_sort: Option<ActionEnvelope>,
    /// Current sort direction, when this column is the active sort.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sorted_ascending: Option<bool>,
}

/// One table row containing cells in the same order as the column declarations.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TableRow {
    /// Stable application identifier used for controlled selection.
    pub id: String,
    /// Preformatted cell text corresponding positionally to table columns.
    pub cells: Vec<String>,
}

/// Content of a rich table cell. The table supplies the column width and cell semantics.
#[derive(Clone, Debug)]
pub enum TableCell {
    /// Text rendered with the table's default typography.
    Text(String),
    /// A retained widget, with its own presentation and interactions.
    Widget(Widget),
}

impl TableCell {
    /// Renders a text value with the table's default typography.
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    /// Places a widget inside the cell. Give interactive controls accessible names.
    pub fn widget(widget: impl Into<Widget>) -> Self {
        Self::Widget(widget.into())
    }
}

impl From<String> for TableCell {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

/// One rich row. Cells are in the same order as the column declarations.
#[derive(Clone, Debug)]
pub struct RichTableRow {
    /// Unique, durable record ID used for selection and retained identity.
    pub id: String,
    /// Text or widgets to display in the row.
    pub cells: Vec<TableCell>,
}

/// Controls whether a data table exposes row-selection controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataTableSelectionMode {
    /// Omit table selection controls and row activation. Rich cell controls remain interactive.
    None,
    /// Allow multiple controlled rows to be selected.
    #[default]
    Multiple,
}

impl Default for TableColumn {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            width: 120.0,
            sortable: false,
            on_sort: None,
            sorted_ascending: None,
        }
    }
}

/// Scrollable controlled data table with row selection.
#[derive(Clone)]
pub struct DataTable {
    /// Stable widget identity used by retained interaction state.
    pub id: WidgetId,
    /// Column definitions in display order.
    pub columns: Vec<TableColumn>,
    /// Row values in display order.
    pub rows: Vec<TableRow>,
    /// Row-selection behaviour. Use [`DataTableSelectionMode::None`] for a
    /// read-only presentation table.
    pub selection_mode: DataTableSelectionMode,
    /// Application-owned set of selected row IDs.
    pub selected_ids: Vec<String>,
    /// Factory that produces an action when a row selection is toggled.
    pub on_selection_change: Option<Arc<dyn Fn(String) -> ActionEnvelope + Send + Sync>>,
    /// Action dispatched when the header's select-all control is toggled.
    ///
    /// Without this the header control is rendered disabled, rather than
    /// offering a checkbox that silently does nothing.
    pub on_select_all: Option<ActionEnvelope>,
    /// Accessible name for the table.
    pub label: Option<String>,
}

impl Default for DataTable {
    fn default() -> Self {
        Self {
            id: WidgetId::explicit("data-table"),
            columns: Vec::new(),
            rows: Vec::new(),
            selection_mode: DataTableSelectionMode::Multiple,
            selected_ids: Vec::new(),
            on_selection_change: None,
            on_select_all: None,
            label: None,
        }
    }
}

impl std::fmt::Debug for DataTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DataTable")
            .field("id", &self.id)
            .field("columns", &self.columns)
            .field("rows_len", &self.rows.len())
            .field("selected_ids_len", &self.selected_ids.len())
            .finish()
    }
}

/// A data table with arbitrary widgets in its cells.
///
/// Construct with [DataTable::with_rich_rows]. Rich rows are not buttons:
/// selection uses the table's checkboxes, leaving cell controls independent.
#[derive(Clone, Debug)]
pub struct RichDataTable {
    table: DataTable,
    rows: Vec<RichTableRow>,
    options: RichTableOptions,
}

#[derive(Clone, Debug, Default)]
struct RichTableOptions {
    align_items: AlignItems,
    selection_labels: Option<SelectionStrings>,
    selection_identifiers: Option<SelectionStrings>,
}

#[derive(Clone, Debug)]
struct SelectionStrings {
    select_all: String,
    rows: Vec<String>,
}

impl RichDataTable {
    /// Aligns the header and body cells vertically, including their checkboxes.
    /// Defaults to [AlignItems::Stretch]. Use [AlignItems::Center] for mixed
    /// controls, such as a tall file button next to a single line of text.
    pub fn align_items(mut self, alignment: AlignItems) -> Self {
        self.options.align_items = alignment;
        self
    }

    /// Names the select-all and row checkboxes without painting extra text.
    ///
    /// The callback receives the durable row ID. It runs immediately so it can
    /// borrow localized display names and the current view's translations.
    pub fn selection_labels(
        mut self,
        select_all: impl Into<String>,
        row_label: impl FnMut(&str) -> String,
    ) -> Self {
        self.options.selection_labels = self.selection_strings(select_all.into(), row_label);
        self
    }

    /// Gives the interactive checkboxes stable identifiers for accessibility
    /// and testing. Use route-unique names independent of order and language.
    pub fn selection_identifiers(
        mut self,
        select_all: impl Into<String>,
        row_identifier: impl FnMut(&str) -> String,
    ) -> Self {
        self.options.selection_identifiers =
            self.selection_strings(select_all.into(), row_identifier);
        self
    }

    fn selection_strings(
        &self,
        select_all: String,
        mut for_row: impl FnMut(&str) -> String,
    ) -> Option<SelectionStrings> {
        (self.table.selection_mode == DataTableSelectionMode::Multiple).then(|| SelectionStrings {
            select_all,
            rows: self.rows.iter().map(|row| for_row(&row.id)).collect(),
        })
    }
}

impl DataTable {
    /// Replaces the text rows with rich rows and keeps the table configuration.
    ///
    /// Use unique, stable table, row and column IDs so auto-identified cell
    /// descendants keep their identity when rows or columns are reordered.
    /// For stateful components that resolve identity during construction, also
    /// key the component before converting it to a cell widget.
    pub fn with_rich_rows(mut self, rows: Vec<RichTableRow>) -> RichDataTable {
        self.rows.clear();
        RichDataTable {
            table: self,
            rows,
            options: RichTableOptions::default(),
        }
    }
}

impl From<DataTable> for Widget {
    fn from(component: DataTable) -> Self {
        let rows = component
            .rows
            .iter()
            .map(|row| (row.id.as_str(), row.cells.as_slice()));
        render_table(&component, rows, None)
    }
}

impl From<RichDataTable> for Widget {
    fn from(component: RichDataTable) -> Self {
        let rows = component
            .rows
            .iter()
            .map(|row| (row.id.as_str(), row.cells.as_slice()));
        render_table(&component.table, rows, Some(&component.options))
    }
}

fn render_table<'a, C: Clone + Into<TableCell> + 'a>(
    this: &DataTable,
    rows: impl ExactSizeIterator<Item = (&'a str, &'a [C])> + Clone,
    options: Option<&RichTableOptions>,
) -> Widget {
    let (_, view) = fission_core::build::current::<()>();
    let rich = options.is_some();
    let align_items = options.map_or(AlignItems::Stretch, |options| options.align_items);
    let labels = options.and_then(|options| options.selection_labels.as_ref());
    let identifiers = options.and_then(|options| options.selection_identifiers.as_ref());
    let converting_id = if rich {
        fission_core::build::converting_widget_id::<RichDataTable>()
    } else {
        fission_core::build::current_widget_id()
    };
    let table_id = converting_id.unwrap_or(this.id);
    let selectable = this.selection_mode == DataTableSelectionMode::Multiple;

    let tokens = &view.env().theme.tokens;

    // Header
    let mut header_cells = Vec::new();
    // Checkbox column
    let all_selected = rows.len() != 0
        && rows
            .clone()
            .all(|(id, _)| this.selected_ids.iter().any(|selected| selected == id));
    if selectable {
        header_cells.push(
            Container::new(
                Checkbox {
                    checked: all_selected,
                    semantics_identifier: identifiers.map(|ids| ids.select_all.clone()),
                    on_toggle: this.on_select_all.clone(),
                    disabled: this.on_select_all.is_none(),
                    ..Default::default()
                }
                .semantics_label(labels.map_or("Select all rows", |labels| &labels.select_all)),
            )
            .width(40.0)
            .flex_shrink(0.0)
            .padding_all(tokens.spacing.s)
            .into(),
        );
    }

    for col in &this.columns {
        let label = Text::new(col.title.clone())
            .color(tokens.colors.text_secondary)
            .size(tokens.typography.font_size_base)
            .weight(tokens.typography.font_weight_medium);
        let affordance: Widget = if col.sortable {
            // The glyph reports the direction currently applied, so the
            // header states the table's order rather than only offering to
            // change it.
            let glyph = match col.sorted_ascending {
                Some(true) => material::navigation::arrow_drop_up::regular(),
                _ => material::navigation::arrow_drop_down::regular(),
            };
            Icon::svg(glyph)
                .size(tokens.spacing.m)
                .color(if col.sorted_ascending.is_some() {
                    tokens.colors.text_primary
                } else {
                    tokens.colors.text_secondary
                })
                .into()
        } else {
            fission_core::ui::widgets::Spacer {
                width: Some(tokens.spacing.m),
                ..Default::default()
            }
            .into()
        };
        let content: Widget = HStack {
            spacing: Some(tokens.spacing.xs),
            children: vec![label.into(), affordance],
        }
        .into();
        let cell: Widget = if col.sortable && col.on_sort.is_some() {
            Button {
                variant: ButtonVariant::Ghost,
                child: Some(content),
                on_press: col.on_sort.clone(),
                // The cell's own padding spaces the title; button padding would shift it off
                // the column it names.
                padding: Some([0.0; 4]),
                ..Default::default()
            }
            .into()
        } else {
            content
        };
        header_cells.push(
            SemanticsRegion::new(
                Container::new(cell)
                    .width(col.width)
                    .padding_all(tokens.spacing.s),
            )
            .role(Role::ColumnHeader)
            .label(col.title.clone())
            .into(),
        );
    }

    let header: Widget = SemanticsRegion::new(
        Container::new(Row {
            gap: Some(0.0),
            align_items,
            children: header_cells,
            ..Default::default()
        })
        .bg(tokens.colors.surface)
        .width_length(Length::percent(100.0))
        .flex_shrink(0.0), // Header shouldn't shrink
    )
    .role(Role::TableRow)
    .into();

    // Rows
    let mut row_nodes = Vec::new();
    for (index, (key, cells)) in rows.enumerate() {
        let row_id = rich.then(|| WidgetId::scoped(table_id.as_u128(), key));
        let is_selected = selectable && this.selected_ids.iter().any(|selected| selected == key);
        let mut row_cells = Vec::new();

        // Checkbox
        let toggle = selectable
            .then(|| this.on_selection_change.as_ref().map(|f| f(key.to_owned())))
            .flatten();
        if selectable {
            row_cells.push(
                Container::new(
                    Checkbox {
                        id: row_id.map(|id| WidgetId::derived(id.as_u128(), &[0])),
                        checked: is_selected,
                        semantics_identifier: identifiers.map(|ids| ids.rows[index].clone()),
                        on_toggle: toggle.clone(),
                        ..Default::default()
                    }
                    .semantics_label(labels.map_or_else(
                        || format!("Select row {key}"),
                        |labels| labels.rows[index].clone(),
                    )),
                )
                .width(40.0)
                .flex_shrink(0.0)
                .padding_all(tokens.spacing.s)
                .into(),
            );
        }

        for (i, cell) in cells.iter().cloned().enumerate() {
            let column = this.columns.get(i);
            let content = match cell.into() {
                TableCell::Text(text) => Text::new(text)
                    .size(tokens.typography.body_medium_size)
                    .color(tokens.colors.text_primary)
                    .into(),
                TableCell::Widget(widget) => widget,
            };
            let mut cell = SemanticsRegion::new(
                Container::new(content)
                    .width(column.map_or(100.0, |col| col.width))
                    .min_width(0.0)
                    .padding_all(tokens.spacing.s),
            )
            .role(Role::TableCell);
            if let Some(row_id) = row_id {
                cell = cell.id(match column.filter(|col| !col.id.is_empty()) {
                    Some(col) => WidgetId::scoped(row_id.as_u128(), &col.id),
                    None => WidgetId::derived(row_id.as_u128(), &[1, i as u32]),
                });
            }
            row_cells.push(cell.into());
        }

        let row_content: Widget = Row {
            gap: Some(0.0),
            align_items,
            children: row_cells,
            ..Default::default()
        }
        .into();

        let row_body = Container::new(row_content).bg(if is_selected {
            tokens.colors.primary.with_alpha(20)
        } else {
            tokens.colors.surface
        });
        let row_node: Widget = if let Some(action) = toggle.filter(|_| !rich) {
            Button {
                variant: ButtonVariant::Ghost,
                child: Some(row_body.into()),
                on_press: Some(action),
                // The cells carry their own padding; button padding would shift the row off
                // the header's columns.
                padding: Some([0.0; 4]),
                content_align: fission_core::ui::ButtonContentAlign::Start,
                ..Default::default()
            }
            .into()
        } else {
            // Without a row button the selection surface must fill the row itself.
            row_body.width_length(Length::percent(100.0)).into()
        };
        let mut row_region = SemanticsRegion::new(row_node).role(Role::TableRow);
        if let Some(row_id) = row_id {
            row_region = row_region.id(row_id);
        }
        if selectable {
            row_region = row_region.selected(is_selected);
        }
        row_nodes.push(row_region.into());

        // Divider
        row_nodes.push(
            Container::new(fission_core::ui::widgets::Spacer::default())
                .height(1.0)
                .bg(tokens.colors.divider)
                .into(),
        );
    }

    let content = Scroll {
        child: Some(
            VStack {
                spacing: Some(0.0),
                children: row_nodes,
            }
            .into(),
        ),
        show_scrollbar: true,
        ..Default::default()
    }
    .into();

    let mut table = SemanticsRegion::new(
        Container::new(VStack {
            spacing: Some(0.0),
            children: vec![header, content],
        })
        .border(tokens.colors.border, 1.0)
        .border_radius(tokens.radii.small),
    )
    .role(Role::Table);
    if let Some(label) = this.label.clone() {
        table = table.label(label);
    }
    table.into()
}
