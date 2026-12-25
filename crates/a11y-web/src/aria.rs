//! What each AccessKit role is on a page, and what a node says of itself in ARIA's attributes.

use std::collections::BTreeMap;

use accesskit::{
    Action, AriaCurrent, AutoComplete, HasPopup, Invalid, Live, Node, Orientation, Role,
    SortDirection, Toggled,
};

pub(crate) type Attributes = BTreeMap<&'static str, String>;

/// How an element tells of what it is, by ARIA's own rules for its role.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Told {
    /// One thing with a name. A browser tells of nothing that stands in it.
    Whole(&'static str),
    /// Something typed into.
    Field(&'static str),
    /// Read by what stands in it.
    Content(&'static str),
    /// Something around others, with a name of its own.
    Frame(&'static str),
    /// Its words.
    Words,
    /// Nothing but what stands in it.
    Bare,
}

pub(crate) fn told(node: &Node) -> Told {
    use Told::*;
    match node.role() {
        Role::Label | Role::TextRun | Role::ListMarker => Words,
        Role::Window
        | Role::GenericContainer
        | Role::Pane
        | Role::ScrollView
        | Role::TitleBar
        | Role::RootWebArea
        | Role::WebView
        | Role::LineBreak => Bare,

        Role::Button | Role::DefaultButton | Role::DisclosureTriangle | Role::ColorWell => {
            Whole("button")
        }
        Role::CheckBox => Whole("checkbox"),
        Role::RadioButton => Whole("radio"),
        Role::Switch => Whole("switch"),
        Role::Tab => Whole("tab"),
        Role::ListBoxOption | Role::MenuListOption => Whole("option"),
        Role::MenuItemCheckBox => Whole("menuitemcheckbox"),
        Role::MenuItemRadio => Whole("menuitemradio"),
        Role::ComboBox => Whole("combobox"),
        Role::Slider => Whole("slider"),
        Role::ProgressIndicator => Whole("progressbar"),
        Role::Meter => Whole("meter"),
        Role::Splitter => Whole("separator"),
        Role::ScrollBar => Whole("scrollbar"),
        Role::Image | Role::SvgRoot | Role::Canvas | Role::GraphicsSymbol => Whole("img"),
        Role::Math => Whole("math"),

        Role::EditableComboBox => Field("combobox"),
        Role::SpinButton => Field("spinbutton"),
        Role::SearchInput => Field("searchbox"),
        Role::TextInput
        | Role::MultilineTextInput
        | Role::DateInput
        | Role::DateTimeInput
        | Role::WeekInput
        | Role::MonthInput
        | Role::TimeInput
        | Role::EmailInput
        | Role::NumberInput
        | Role::PasswordInput
        | Role::PhoneNumberInput
        | Role::UrlInput => Field("textbox"),

        Role::Link => Content("link"),
        Role::MenuItem => Content("menuitem"),
        Role::TreeItem => Content("treeitem"),
        Role::ListItem => Content("listitem"),
        Role::Row | Role::LayoutTableRow => Content("row"),
        Role::Cell | Role::LayoutTableCell => Content("cell"),
        Role::GridCell => Content("gridcell"),
        Role::RowHeader => Content("rowheader"),
        Role::ColumnHeader => Content("columnheader"),
        Role::Heading => Content("heading"),
        Role::Tooltip => Content("tooltip"),
        Role::Status => Content("status"),
        Role::Alert => Content("alert"),
        Role::Timer => Content("timer"),
        Role::Marquee => Content("marquee"),
        Role::Note | Role::Comment => Content("note"),
        Role::Paragraph => Content("paragraph"),
        Role::Blockquote => Content("blockquote"),
        Role::Code => Content("code"),
        Role::Emphasis => Content("emphasis"),
        Role::Strong => Content("strong"),
        Role::Caption | Role::FigureCaption | Role::Legend => Content("caption"),
        Role::Term => Content("term"),
        Role::Definition => Content("definition"),
        Role::Time => Content("time"),

        Role::Dialog => Frame("dialog"),
        Role::AlertDialog => Frame("alertdialog"),
        Role::List | Role::DescriptionList => Frame("list"),
        Role::ListBox | Role::MenuListPopup => Frame("listbox"),
        Role::Menu => Frame("menu"),
        Role::MenuBar => Frame("menubar"),
        Role::TabList => Frame("tablist"),
        Role::TabPanel => Frame("tabpanel"),
        Role::RadioGroup => Frame("radiogroup"),
        Role::Tree => Frame("tree"),
        Role::Table | Role::LayoutTable => Frame("table"),
        Role::Grid | Role::ListGrid => Frame("grid"),
        Role::TreeGrid => Frame("treegrid"),
        Role::RowGroup => Frame("rowgroup"),
        Role::Toolbar => Frame("toolbar"),
        Role::Log | Role::Terminal => Frame("log"),
        Role::Feed => Frame("feed"),
        Role::Article => Frame("article"),
        Role::Document => Frame("document"),
        Role::Application => Frame("application"),
        Role::Region => Frame("region"),
        Role::Navigation => Frame("navigation"),
        Role::Main => Frame("main"),
        Role::Banner | Role::Header => Frame("banner"),
        Role::ContentInfo | Role::Footer => Frame("contentinfo"),
        Role::Complementary => Frame("complementary"),
        Role::Search => Frame("search"),
        Role::Form => Frame("form"),
        Role::Figure => Frame("figure"),
        _ => Content("group"),
    }
}

pub(crate) fn is_called_by_what_it_holds(role: &str) -> bool {
    matches!(
        role,
        "link"
            | "menuitem"
            | "treeitem"
            | "row"
            | "cell"
            | "gridcell"
            | "rowheader"
            | "columnheader"
            | "heading"
            | "tooltip"
    )
}

pub(crate) fn states(node: &Node, role: &str, of: Option<usize>) -> Attributes {
    let mut said = Attributes::new();
    let mut say = |attribute, value: Option<String>| {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            said.insert(attribute, value);
        }
    };
    let owned = |text: Option<&str>| text.map(str::to_owned);
    let yes = |is: bool| is.then(|| "true".to_owned());
    let number = |number: Option<usize>| number.map(|number| number.to_string());
    let counted = |from_zero: Option<usize>| number(from_zero.map(|held| held + 1));
    let of = of.map_or_else(|| "-1".to_owned(), |of| of.to_string());
    let set = node.position_in_set().map(|_| of);

    say("aria-description", owned(node.description()));
    say("aria-roledescription", owned(node.role_description()));
    say("aria-keyshortcuts", owned(node.keyboard_shortcut()));
    say("aria-disabled", yes(node.is_disabled()));
    say("aria-busy", yes(node.is_busy()));
    say("aria-modal", yes(node.is_modal()));
    say("aria-multiselectable", yes(node.is_multiselectable()));
    say(
        "aria-expanded",
        node.is_expanded().map(|open| open.to_string()),
    );
    say("aria-level", counted(node.level()));
    say("aria-posinset", counted(node.position_in_set()));
    say("aria-setsize", set);
    say("aria-rowindex", counted(node.row_index()));
    say("aria-colindex", counted(node.column_index()));
    say("aria-rowcount", number(node.row_count()));
    say("aria-colcount", number(node.column_count()));
    say("aria-rowspan", number(node.row_span()));
    say("aria-colspan", number(node.column_span()));
    say("aria-live", node.live().map(live));
    say("aria-atomic", yes(node.is_live_atomic()));
    say("aria-haspopup", node.has_popup().map(popup));
    say("aria-current", node.aria_current().map(current));
    say("aria-sort", node.sort_direction().map(sort));
    say("aria-orientation", node.orientation().map(orientation));

    let toggled = node.toggled().map(|toggled| match toggled {
        Toggled::True => "true".to_owned(),
        Toggled::False => "false".to_owned(),
        Toggled::Mixed => "mixed".to_owned(),
    });
    let selected = node.is_selected().map(|selected| selected.to_string());
    match role {
        "radio" | "menuitemradio" => {
            let checked = toggled.or(selected);
            say("aria-checked", checked.or_else(|| Some("false".into())));
        }
        "checkbox" | "switch" | "menuitemcheckbox" => {
            say("aria-checked", toggled.or_else(|| Some("false".into())));
        }
        "option" | "tab" | "row" | "gridcell" | "columnheader" | "rowheader" | "treeitem" => {
            say("aria-selected", selected);
            say("aria-checked", toggled);
        }
        _ => {
            say("aria-pressed", toggled.filter(|_| role == "button"));
            say(
                "aria-current",
                selected.filter(|selected| selected == "true"),
            );
        }
    }

    if matches!(
        role,
        "slider" | "progressbar" | "meter" | "separator" | "scrollbar" | "spinbutton"
    ) {
        say(
            "aria-valuenow",
            node.numeric_value().map(|now| now.to_string()),
        );
        say(
            "aria-valuemin",
            node.min_numeric_value().map(|min| min.to_string()),
        );
        say(
            "aria-valuemax",
            node.max_numeric_value().map(|max| max.to_string()),
        );
        say("aria-valuetext", owned(node.value()));
    }
    if matches!(role, "textbox" | "searchbox" | "combobox" | "spinbutton") {
        say("aria-placeholder", owned(node.placeholder()));
        say("aria-required", yes(node.is_required()));
        say("aria-readonly", yes(node.is_read_only()));
        say("aria-invalid", node.invalid().map(invalid));
        say("aria-autocomplete", node.auto_complete().map(completes));
    }
    if node.role() == Role::MultilineTextInput {
        say("aria-multiline", Some("true".into()));
    }
    if node.supports_action(Action::Focus) {
        say("tabindex", Some("-1".into()));
    }
    said
}

fn live(live: Live) -> String {
    match live {
        Live::Off => "off",
        Live::Polite => "polite",
        Live::Assertive => "assertive",
    }
    .into()
}

fn popup(popup: HasPopup) -> String {
    match popup {
        HasPopup::Menu => "menu",
        HasPopup::Listbox => "listbox",
        HasPopup::Tree => "tree",
        HasPopup::Grid => "grid",
        HasPopup::Dialog => "dialog",
    }
    .into()
}

fn current(current: AriaCurrent) -> String {
    match current {
        AriaCurrent::False => "false",
        AriaCurrent::True => "true",
        AriaCurrent::Page => "page",
        AriaCurrent::Step => "step",
        AriaCurrent::Location => "location",
        AriaCurrent::Date => "date",
        AriaCurrent::Time => "time",
    }
    .into()
}

fn sort(sort: SortDirection) -> String {
    match sort {
        SortDirection::Ascending => "ascending",
        SortDirection::Descending => "descending",
        SortDirection::Other => "other",
    }
    .into()
}

fn orientation(orientation: Orientation) -> String {
    match orientation {
        Orientation::Horizontal => "horizontal",
        Orientation::Vertical => "vertical",
    }
    .into()
}

fn invalid(invalid: Invalid) -> String {
    match invalid {
        Invalid::True => "true",
        Invalid::Grammar => "grammar",
        Invalid::Spelling => "spelling",
    }
    .into()
}

fn completes(completes: AutoComplete) -> String {
    match completes {
        AutoComplete::Inline => "inline",
        AutoComplete::List => "list",
        AutoComplete::Both => "both",
    }
    .into()
}
