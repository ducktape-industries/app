//! The gpui values the view wire carries (view-gpui) as the app's gpui draws them. Each is
//! taken apart whole, so a field or variant either side adds stops the build here. A view's
//! element ids are keyed per process, so no id a view sends can steer a node's path hash.

use gpui_kit as kit;
use std::fmt::Debug;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, LazyLock};

static VIEW_ID_KEYS: LazyLock<RandomState> = LazyLock::new(RandomState::new);
use view_wire::gpui as sdk;

macro_rules! same {
    ($from:ident => $to:ident, $value:expr, $kind:ident { $($variant:ident),* $(,)? }) => {
        match $value {
            $($from::$kind::$variant => $to::$kind::$variant,)*
        }
    };
}

macro_rules! convert {
    ($from:ident => $to:ident) => {
        pub(crate) fn style(style: &$from::StyleRefinement) -> $to::StyleRefinement {
            let $from::StyleRefinement {
                display,
                visibility,
                overflow,
                scrollbar_width,
                allow_concurrent_scroll,
                restrict_scroll_to_axis,
                position,
                inset,
                size,
                min_size,
                max_size,
                aspect_ratio,
                margin,
                padding,
                border_widths,
                align_items,
                align_self,
                align_content,
                justify_content,
                gap,
                flex_direction,
                flex_wrap,
                flex_basis,
                flex_grow,
                flex_shrink,
                background,
                border_color,
                border_style,
                corner_radii,
                box_shadow,
                text,
                mouse_cursor,
                opacity,
                grid_cols,
                grid_rows,
                grid_location,
                #[cfg(debug_assertions)]
                debug,
                #[cfg(debug_assertions)]
                debug_below,
            } = style;
            $to::StyleRefinement {
                display: display
                    .map(|value| same!($from => $to, value, Display { Block, Flex, Grid, None })),
                visibility: visibility
                    .map(|value| same!($from => $to, value, Visibility { Visible, Hidden })),
                overflow: $to::PointRefinement {
                    x: overflow.x.map(self::overflow),
                    y: overflow.y.map(self::overflow),
                },
                scrollbar_width: scrollbar_width.map(absolute),
                allow_concurrent_scroll: *allow_concurrent_scroll,
                restrict_scroll_to_axis: *restrict_scroll_to_axis,
                position: position
                    .map(|value| same!($from => $to, value, Position { Relative, Absolute })),
                inset: edges(inset, length),
                size: sizes(size, length),
                min_size: sizes(min_size, length),
                max_size: sizes(max_size, length),
                aspect_ratio: *aspect_ratio,
                margin: edges(margin, length),
                padding: edges(padding, definite),
                border_widths: edges(border_widths, absolute),
                align_items: align_items.map(align),
                align_self: align_self.map(align),
                align_content: align_content.map(justify),
                justify_content: justify_content.map(justify),
                gap: sizes(gap, definite),
                flex_direction: flex_direction.map(|value| {
                    same!($from => $to, value, FlexDirection { Row, Column, RowReverse, ColumnReverse })
                }),
                flex_wrap: flex_wrap.map(|value| {
                    same!($from => $to, value, FlexWrap { NoWrap, Wrap, WrapReverse })
                }),
                flex_basis: flex_basis.map(length),
                flex_grow: *flex_grow,
                flex_shrink: *flex_shrink,
                background: background.as_ref().map(|value| match value {
                    $from::Fill::Color(color) => $to::Fill::Color(self::background(*color)),
                }),
                border_color: border_color.map(hsla),
                border_style: border_style
                    .map(|value| same!($from => $to, value, BorderStyle { Solid, Dashed })),
                corner_radii: corners(corner_radii, absolute),
                box_shadow: box_shadow
                    .as_ref()
                    .map(|shadows| shadows.iter().map(shadow).collect()),
                text: text_style(text),
                mouse_cursor: mouse_cursor.map(cursor),
                opacity: *opacity,
                grid_cols: grid_cols.map(grid_template),
                grid_rows: grid_rows.map(grid_template),
                grid_location: grid_location.as_ref().map(self::grid_location),
                #[cfg(debug_assertions)]
                debug: *debug,
                #[cfg(debug_assertions)]
                debug_below: *debug_below,
            }
        }

        pub(crate) fn hsla(value: $from::Hsla) -> $to::Hsla {
            let $from::Hsla { h, s, l, a } = value;
            $to::Hsla { h, s, l, a }
        }

        pub(crate) fn pixels(value: $from::Pixels) -> $to::Pixels {
            $to::px(value.as_f32())
        }

        pub(crate) fn point<
            A: Clone + Debug + Default + PartialEq,
            B: Clone + Debug + Default + PartialEq,
        >(
            value: $from::Point<A>,
            each: impl Fn(A) -> B,
        ) -> $to::Point<B> {
            let $from::Point { x, y } = value;
            $to::Point { x: each(x), y: each(y) }
        }

        pub(crate) fn overflow(value: $from::Overflow) -> $to::Overflow {
            same!($from => $to, value, Overflow { Visible, Clip, Hidden, Scroll })
        }

        fn absolute(value: $from::AbsoluteLength) -> $to::AbsoluteLength {
            match value {
                $from::AbsoluteLength::Pixels(value) => $to::AbsoluteLength::Pixels(pixels(value)),
                $from::AbsoluteLength::Rems(value) => $to::AbsoluteLength::Rems($to::Rems(value.0)),
            }
        }

        fn definite(value: $from::DefiniteLength) -> $to::DefiniteLength {
            match value {
                $from::DefiniteLength::Absolute(value) => {
                    $to::DefiniteLength::Absolute(absolute(value))
                }
                $from::DefiniteLength::Fraction(value) => $to::DefiniteLength::Fraction(value),
            }
        }

        fn length(value: $from::Length) -> $to::Length {
            match value {
                $from::Length::Definite(value) => $to::Length::Definite(definite(value)),
                $from::Length::Auto => $to::Length::Auto,
            }
        }

        fn edges<
            A: Clone + Debug + Default + PartialEq,
            B: Clone + Debug + Default + PartialEq,
        >(
            value: &$from::EdgesRefinement<A>,
            each: impl Fn(A) -> B,
        ) -> $to::EdgesRefinement<B> {
            let $from::EdgesRefinement {
                top,
                right,
                bottom,
                left,
            } = value;
            $to::EdgesRefinement {
                top: top.clone().map(&each),
                right: right.clone().map(&each),
                bottom: bottom.clone().map(&each),
                left: left.clone().map(&each),
            }
        }

        fn sizes<
            A: Clone + Debug + Default + PartialEq,
            B: Clone + Debug + Default + PartialEq,
        >(
            value: &$from::SizeRefinement<A>,
            each: impl Fn(A) -> B,
        ) -> $to::SizeRefinement<B> {
            let $from::SizeRefinement { width, height } = value;
            $to::SizeRefinement {
                width: width.clone().map(&each),
                height: height.clone().map(&each),
            }
        }

        fn corners<
            A: Clone + Debug + Default + PartialEq,
            B: Clone + Debug + Default + PartialEq,
        >(
            value: &$from::CornersRefinement<A>,
            each: impl Fn(A) -> B,
        ) -> $to::CornersRefinement<B> {
            let $from::CornersRefinement {
                top_left,
                top_right,
                bottom_right,
                bottom_left,
            } = value;
            $to::CornersRefinement {
                top_left: top_left.clone().map(&each),
                top_right: top_right.clone().map(&each),
                bottom_right: bottom_right.clone().map(&each),
                bottom_left: bottom_left.clone().map(&each),
            }
        }

        fn align(value: $from::AlignItems) -> $to::AlignItems {
            same!(
                $from => $to,
                value,
                AlignItems { Start, End, FlexStart, FlexEnd, Center, Baseline, Stretch }
            )
        }

        fn justify(value: $from::AlignContent) -> $to::AlignContent {
            same!(
                $from => $to,
                value,
                AlignContent {
                    Start,
                    End,
                    FlexStart,
                    FlexEnd,
                    Center,
                    Stretch,
                    SpaceBetween,
                    SpaceEvenly,
                    SpaceAround,
                }
            )
        }

        fn shadow(value: &$from::BoxShadow) -> $to::BoxShadow {
            let $from::BoxShadow {
                color,
                offset,
                blur_radius,
                spread_radius,
                inset,
            } = value;
            $to::BoxShadow {
                color: hsla(*color),
                offset: point(*offset, pixels),
                blur_radius: pixels(*blur_radius),
                spread_radius: pixels(*spread_radius),
                inset: *inset,
            }
        }

        fn features(value: &$from::FontFeatures) -> $to::FontFeatures {
            $to::FontFeatures(value.0.clone())
        }

        fn fallbacks(value: &$from::FontFallbacks) -> $to::FontFallbacks {
            $to::FontFallbacks(value.0.clone())
        }

        fn weight(value: $from::FontWeight) -> $to::FontWeight {
            $to::FontWeight(value.0)
        }

        fn slant(value: $from::FontStyle) -> $to::FontStyle {
            same!($from => $to, value, FontStyle { Normal, Italic, Oblique })
        }

        fn underline(value: &$from::UnderlineStyle) -> $to::UnderlineStyle {
            let $from::UnderlineStyle {
                thickness,
                color,
                wavy,
            } = value;
            $to::UnderlineStyle {
                thickness: pixels(*thickness),
                color: color.map(hsla),
                wavy: *wavy,
            }
        }

        fn strikethrough(value: &$from::StrikethroughStyle) -> $to::StrikethroughStyle {
            let $from::StrikethroughStyle { thickness, color } = value;
            $to::StrikethroughStyle {
                thickness: pixels(*thickness),
                color: color.map(hsla),
            }
        }

        fn white_space(value: $from::WhiteSpace) -> $to::WhiteSpace {
            same!($from => $to, value, WhiteSpace { Normal, Nowrap })
        }

        fn text_overflow(value: &$from::TextOverflow) -> $to::TextOverflow {
            match value {
                $from::TextOverflow::Truncate(ellipsis) => $to::TextOverflow::Truncate(ellipsis.clone()),
                $from::TextOverflow::TruncateStart(ellipsis) => {
                    $to::TextOverflow::TruncateStart(ellipsis.clone())
                }
                $from::TextOverflow::TruncateMiddle(ellipsis) => {
                    $to::TextOverflow::TruncateMiddle(ellipsis.clone())
                }
            }
        }

        fn text_align(value: $from::TextAlign) -> $to::TextAlign {
            same!($from => $to, value, TextAlign { Left, Center, Right })
        }

        fn cursor(value: $from::CursorStyle) -> $to::CursorStyle {
            same!(
                $from => $to,
                value,
                CursorStyle {
                    Arrow,
                    IBeam,
                    Crosshair,
                    ClosedHand,
                    OpenHand,
                    PointingHand,
                    ResizeLeft,
                    ResizeRight,
                    ResizeLeftRight,
                    ResizeUp,
                    ResizeDown,
                    ResizeUpDown,
                    ResizeUpLeftDownRight,
                    ResizeUpRightDownLeft,
                    ResizeColumn,
                    ResizeRow,
                    IBeamCursorForVerticalLayout,
                    OperationNotAllowed,
                    DragLink,
                    DragCopy,
                    ContextualMenu,
                }
            )
        }

        fn grid_template(value: $from::GridTemplate) -> $to::GridTemplate {
            let $from::GridTemplate { repeat, min_size } = value;
            $to::GridTemplate {
                repeat,
                min_size: same!(
                    $from => $to,
                    min_size,
                    GridTemplateMinSize { Zero, MinContent, MaxContent }
                ),
            }
        }

        fn grid_location(value: &$from::GridLocation) -> $to::GridLocation {
            let $from::GridLocation { row, column } = value;
            $to::GridLocation {
                row: placement(row.start)..placement(row.end),
                column: placement(column.start)..placement(column.end),
            }
        }

        fn placement(value: $from::GridPlacement) -> $to::GridPlacement {
            match value {
                $from::GridPlacement::Line(line) => $to::GridPlacement::Line(line),
                $from::GridPlacement::Span(span) => $to::GridPlacement::Span(span),
                $from::GridPlacement::Auto => $to::GridPlacement::Auto,
            }
        }
    };
}

convert!(sdk => kit);

fn stop(value: sdk::LinearColorStop) -> kit::LinearColorStop {
    let sdk::LinearColorStop { color, percentage } = value;
    kit::LinearColorStop {
        color: hsla(color),
        percentage,
    }
}

fn space(value: sdk::ColorSpace) -> kit::ColorSpace {
    same!(sdk => kit, value, ColorSpace { Srgb, Oklab })
}

fn text_style(text: &sdk::TextStyleRefinement) -> kit::TextStyleRefinement {
    let sdk::TextStyleRefinement {
        color,
        font_family,
        font_features,
        font_fallbacks,
        font_size,
        line_height,
        font_weight,
        font_style,
        background_color,
        underline,
        strikethrough,
        white_space,
        text_overflow,
        text_align,
        line_clamp,
        retired_letter_spacing: _,
    } = text;
    kit::TextStyleRefinement {
        color: color.map(hsla),
        font_family: font_family.clone(),
        font_features: font_features.as_ref().map(features),
        font_fallbacks: font_fallbacks.as_ref().map(fallbacks),
        font_size: font_size.map(absolute),
        line_height: line_height.map(definite),
        font_weight: font_weight.map(weight),
        font_style: font_style.map(slant),
        background_color: background_color.map(hsla),
        underline: underline.as_ref().map(self::underline),
        strikethrough: strikethrough.as_ref().map(self::strikethrough),
        white_space: white_space.map(self::white_space),
        text_overflow: text_overflow.as_ref().map(self::text_overflow),
        text_align: text_align.map(self::text_align),
        line_clamp: *line_clamp,
    }
}

pub(crate) fn background(value: sdk::Background) -> kit::Background {
    if let Some(color) = value.as_solid() {
        return kit::solid_background(hsla(color));
    }
    match value.as_linear_gradient() {
        Some((angle, [from, to], color_space)) => {
            kit::linear_gradient(angle, stop(from), stop(to)).color_space(space(color_space))
        }
        None => kit::Background::default(),
    }
}

pub(crate) fn highlight(value: &view_wire::RichTextHighlightStyle) -> kit::HighlightStyle {
    let view_wire::RichTextHighlightStyle {
        color,
        font_weight,
        font_style,
        background_color,
        underline,
        strikethrough,
        fade_out,
    } = value;
    kit::HighlightStyle {
        color: color.map(hsla),
        font_weight: font_weight.map(weight),
        font_style: font_style.map(slant),
        background_color: background_color.map(hsla),
        underline: underline.as_ref().map(self::underline),
        strikethrough: strikethrough.as_ref().map(self::strikethrough),
        fade_out: *fade_out,
    }
}

pub(crate) fn text_run(value: &view_wire::RichTextRun) -> kit::TextRun {
    let view_wire::RichTextRun {
        len,
        font_family,
        font_features,
        font_fallbacks,
        font_weight,
        font_style,
        color,
        background_color,
        underline,
        strikethrough,
    } = value;
    kit::TextRun {
        len: *len,
        font: kit::Font {
            family: font_family.clone(),
            features: features(font_features),
            fallbacks: font_fallbacks.as_ref().map(fallbacks),
            weight: weight(*font_weight),
            style: slant(*font_style),
        },
        color: hsla(*color),
        background_color: background_color.map(hsla),
        underline: underline.as_ref().map(self::underline),
        strikethrough: strikethrough.as_ref().map(self::strikethrough),
    }
}

pub(crate) fn element_id(value: &sdk::ElementId) -> kit::ElementId {
    let sent = as_sent(value);
    let key = VIEW_ID_KEYS.hash_one(&sent);
    kit::ElementId::NamedChild(Arc::new(sent), format!("{key:016x}").into())
}

fn as_sent(value: &sdk::ElementId) -> kit::ElementId {
    match value {
        sdk::ElementId::View(id) => kit::ElementId::View(kit::EntityId::from(id.as_u64())),
        sdk::ElementId::Integer(id) => kit::ElementId::Integer(*id),
        sdk::ElementId::Name(name) => kit::ElementId::Name(name.clone()),
        sdk::ElementId::Uuid(id) => kit::ElementId::Uuid(*id),
        sdk::ElementId::FocusHandle(id) => kit::ElementId::FocusHandle(kit::FocusId::from(
            slotmap::KeyData::from_ffi(slotmap::Key::data(id).as_ffi()),
        )),
        sdk::ElementId::NamedInteger(name, id) => kit::ElementId::NamedInteger(name.clone(), *id),
        sdk::ElementId::Path(path) => kit::ElementId::Path(path.clone()),
        sdk::ElementId::CodeLocation(location) => kit::ElementId::CodeLocation(*location),
        sdk::ElementId::NamedChild(parent, name) => {
            kit::ElementId::NamedChild(Arc::new(as_sent(parent)), name.clone())
        }
        sdk::ElementId::OpaqueId(id) => kit::ElementId::OpaqueId(*id),
    }
}

pub(crate) fn text_input(value: &sdk::TextInputConfiguration) -> kit::TextInputConfiguration {
    let sdk::TextInputConfiguration {
        autocorrect,
        autocapitalize,
        suggestions,
        input_action,
        virtual_keyboard: _,
        secure: _,
    } = value;
    kit::TextInputConfiguration {
        autocorrect: *autocorrect,
        autocapitalize: same!(
            sdk => kit,
            *autocapitalize,
            Autocapitalize { None, Words, Sentences, Characters }
        ),
        suggestions: *suggestions,
        input_action: same!(
            sdk => kit,
            *input_action,
            TextInputAction { Unspecified, Enter, Done, Go, Next, Previous, Search, Send }
        ),
        ..Default::default()
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) mod from_app {
    use gpui_kit as kit;
    use std::fmt::Debug;
    use view_wire::gpui as sdk;

    convert!(kit => sdk);

    fn text_style(text: &kit::TextStyleRefinement) -> sdk::TextStyleRefinement {
        let kit::TextStyleRefinement {
            color,
            font_family,
            font_features,
            font_fallbacks,
            font_size,
            line_height,
            font_weight,
            font_style,
            background_color,
            underline,
            strikethrough,
            white_space,
            text_overflow,
            text_align,
            line_clamp,
        } = text;
        sdk::TextStyleRefinement {
            color: color.map(hsla),
            font_family: font_family.clone(),
            font_features: font_features.as_ref().map(features),
            font_fallbacks: font_fallbacks.as_ref().map(fallbacks),
            font_size: font_size.map(absolute),
            line_height: line_height.map(definite),
            font_weight: font_weight.map(weight),
            font_style: font_style.map(slant),
            background_color: background_color.map(hsla),
            underline: underline.as_ref().map(self::underline),
            strikethrough: strikethrough.as_ref().map(self::strikethrough),
            white_space: white_space.map(self::white_space),
            text_overflow: text_overflow.as_ref().map(self::text_overflow),
            text_align: text_align.map(self::text_align),
            line_clamp: *line_clamp,
            retired_letter_spacing: None,
        }
    }

    fn background(value: kit::Background) -> sdk::Background {
        match value.as_solid() {
            Some(color) => sdk::solid_background(hsla(color)),
            None => sdk::Background::default(),
        }
    }

    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "what a view sends has whatever size it was given"
    )]
    fn a_style_crosses_both_ways_unchanged() {
        use gpui_kit::Styled as _;
        let drawn = kit::div()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .gap(kit::px(3.))
            .w(kit::rems(2.))
            .h_full()
            .min_w(kit::px(10.))
            .max_h(kit::relative(0.5))
            .p(kit::px(4.))
            .mx_auto()
            .border_2()
            .border_color(kit::rgb(0x112233))
            .rounded(kit::px(6.))
            .bg(kit::rgb(0x445566))
            .opacity(0.5)
            .overflow_hidden()
            .absolute()
            .top(kit::px(1.))
            .cursor_pointer()
            .text_color(kit::rgb(0x778899))
            .text_size(kit::px(13.))
            .line_height(kit::relative(1.2))
            .font_weight(kit::FontWeight::BOLD)
            .italic()
            .underline()
            .line_through()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_center()
            .line_clamp(2)
            .shadow_md()
            .grid()
            .grid_cols(3)
            .col_span(2)
            .style()
            .clone();
        assert_eq!(super::style(&style(&drawn)), drawn);
    }
}

pub(crate) mod view {
    use gpui_kit as kit;
    use view_wire::gpui as sdk;

    pub(crate) trait ToWire<T> {
        fn to_wire(&self) -> T;
    }

    macro_rules! to_wire {
        ($($kit:ty => $wire:ty, $via:ident;)*) => {
            $(impl ToWire<$wire> for $kit {
                fn to_wire(&self) -> $wire {
                    <$wire>::from(&$via(self))
                }
            })*
        };
    }

    to_wire! {
        kit::MouseDownEvent => view_wire::interactivity::MouseDown, mouse_down;
        kit::MouseUpEvent => view_wire::interactivity::MouseUp, mouse_up;
        kit::MouseMoveEvent => view_wire::interactivity::MouseMove, mouse_move;
        kit::MouseExitEvent => view_wire::interactivity::MouseExit, mouse_exit;
        kit::MousePressureEvent => view_wire::interactivity::MousePressure, mouse_pressure;
        kit::ScrollEvent => view_wire::interactivity::ScrollWheel, scroll;
        kit::PinchEvent => view_wire::interactivity::Pinch, pinch;
        kit::KeyDownEvent => view_wire::interactivity::KeyDown, key_down;
        kit::KeyUpEvent => view_wire::interactivity::KeyUp, key_up;
        kit::ModifiersChangedEvent => view_wire::interactivity::ModifiersChanged, modifiers_changed;
        kit::ClickEvent => view_wire::click::Click, click;
        kit::Keystroke => view_wire::keyboard::KeyState, keystroke;
    }

    pub(crate) fn element_id(value: &kit::ElementId) -> sdk::ElementId {
        match value {
            kit::ElementId::View(id) => sdk::ElementId::View(sdk::EntityId::from(id.as_u64())),
            kit::ElementId::Integer(id) => sdk::ElementId::Integer(*id),
            kit::ElementId::Name(name) => sdk::ElementId::Name(name.clone()),
            kit::ElementId::Uuid(id) => sdk::ElementId::Uuid(*id),
            kit::ElementId::FocusHandle(id) => sdk::ElementId::FocusHandle(sdk::FocusId::from(
                slotmap::KeyData::from_ffi(slotmap::Key::data(id).as_ffi()),
            )),
            kit::ElementId::NamedInteger(name, id) => {
                sdk::ElementId::NamedInteger(name.clone(), *id)
            }
            kit::ElementId::Path(path) => sdk::ElementId::Path(path.clone()),
            kit::ElementId::CodeLocation(location) => sdk::ElementId::CodeLocation(*location),
            kit::ElementId::NamedChild(parent, name) => {
                sdk::ElementId::NamedChild(std::sync::Arc::new(element_id(parent)), name.clone())
            }
            kit::ElementId::OpaqueId(id) => sdk::ElementId::OpaqueId(*id),
        }
    }

    pub(crate) fn pixels(value: kit::Pixels) -> sdk::Pixels {
        sdk::px(value.as_f32())
    }

    pub(crate) fn position(value: kit::Point<kit::Pixels>) -> sdk::Point<sdk::Pixels> {
        let kit::Point { x, y } = value;
        sdk::Point {
            x: pixels(x),
            y: pixels(y),
        }
    }

    pub(crate) fn bounds(value: kit::Bounds<kit::Pixels>) -> sdk::Bounds<sdk::Pixels> {
        let kit::Bounds { origin, size } = value;
        let kit::Size { width, height } = size;
        sdk::Bounds {
            origin: position(origin),
            size: sdk::Size {
                width: pixels(width),
                height: pixels(height),
            },
        }
    }

    pub(crate) fn modifiers(value: kit::Modifiers) -> sdk::Modifiers {
        let kit::Modifiers {
            control,
            alt,
            shift,
            platform,
            function,
        } = value;
        sdk::Modifiers {
            control,
            alt,
            shift,
            platform,
            function,
        }
    }

    pub(crate) fn button(value: kit::MouseButton) -> sdk::MouseButton {
        match value {
            kit::MouseButton::Left => sdk::MouseButton::Left,
            kit::MouseButton::Right => sdk::MouseButton::Right,
            kit::MouseButton::Middle => sdk::MouseButton::Middle,
            kit::MouseButton::Navigate(direction) => sdk::MouseButton::Navigate(same!(
                kit => sdk,
                direction,
                NavigationDirection { Back, Forward }
            )),
        }
    }

    pub(crate) fn keystroke(value: &kit::Keystroke) -> sdk::Keystroke {
        let kit::Keystroke {
            modifiers,
            key,
            key_char,
        } = value;
        sdk::Keystroke {
            modifiers: self::modifiers(*modifiers),
            key: key.clone(),
            key_char: key_char.clone(),
        }
    }

    pub(crate) fn touch_phase(value: kit::TouchPhase) -> sdk::TouchPhase {
        same!(kit => sdk, value, TouchPhase { Started, Moved, Ended, Cancelled })
    }

    pub(crate) fn mouse_down(value: &kit::MouseDownEvent) -> sdk::MouseDownEvent {
        let kit::MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse,
        } = value;
        sdk::MouseDownEvent {
            button: self::button(*button),
            position: self::position(*position),
            modifiers: self::modifiers(*modifiers),
            click_count: *click_count,
            first_mouse: *first_mouse,
        }
    }

    pub(crate) fn mouse_up(value: &kit::MouseUpEvent) -> sdk::MouseUpEvent {
        let kit::MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        } = value;
        sdk::MouseUpEvent {
            button: self::button(*button),
            position: self::position(*position),
            modifiers: self::modifiers(*modifiers),
            click_count: *click_count,
        }
    }

    pub(crate) fn mouse_move(value: &kit::MouseMoveEvent) -> sdk::MouseMoveEvent {
        let kit::MouseMoveEvent {
            position,
            pressed_button,
            modifiers,
        } = value;
        sdk::MouseMoveEvent {
            position: self::position(*position),
            pressed_button: pressed_button.map(button),
            modifiers: self::modifiers(*modifiers),
        }
    }

    pub(crate) fn mouse_exit(value: &kit::MouseExitEvent) -> sdk::MouseExitEvent {
        let kit::MouseExitEvent {
            position,
            pressed_button,
            modifiers,
        } = value;
        sdk::MouseExitEvent {
            position: self::position(*position),
            pressed_button: pressed_button.map(button),
            modifiers: self::modifiers(*modifiers),
        }
    }

    pub(crate) fn mouse_pressure(value: &kit::MousePressureEvent) -> sdk::MousePressureEvent {
        let kit::MousePressureEvent {
            pressure,
            stage,
            position,
            modifiers,
        } = value;
        sdk::MousePressureEvent {
            pressure: *pressure,
            stage: same!(kit => sdk, stage, PressureStage { Zero, Normal, Force }),
            position: self::position(*position),
            modifiers: self::modifiers(*modifiers),
        }
    }

    pub(crate) fn scroll(value: &kit::ScrollEvent) -> sdk::ScrollEvent {
        let kit::ScrollEvent {
            position,
            delta,
            modifiers,
            touch_phase,
            source,
        } = value;
        sdk::ScrollEvent {
            position: self::position(*position),
            delta: match delta {
                kit::ScrollDelta::Pixels(delta) => sdk::ScrollDelta::Pixels(self::position(*delta)),
                kit::ScrollDelta::Lines(kit::Point { x, y }) => {
                    sdk::ScrollDelta::Lines(sdk::Point { x: *x, y: *y })
                }
            },
            modifiers: self::modifiers(*modifiers),
            touch_phase: self::touch_phase(*touch_phase),
            source: same!(kit => sdk, source, ScrollSource { Pointer, Touch }),
        }
    }

    pub(crate) fn pinch(value: &kit::PinchEvent) -> sdk::PinchEvent {
        let kit::PinchEvent {
            position,
            delta,
            modifiers,
            phase,
        } = value;
        sdk::PinchEvent {
            position: self::position(*position),
            delta: *delta,
            modifiers: self::modifiers(*modifiers),
            phase: self::touch_phase(*phase),
        }
    }

    pub(crate) fn key_down(value: &kit::KeyDownEvent) -> sdk::KeyDownEvent {
        let kit::KeyDownEvent {
            keystroke,
            is_held,
            prefer_character_input,
        } = value;
        sdk::KeyDownEvent {
            keystroke: self::keystroke(keystroke),
            is_held: *is_held,
            prefer_character_input: *prefer_character_input,
        }
    }

    pub(crate) fn key_up(value: &kit::KeyUpEvent) -> sdk::KeyUpEvent {
        let kit::KeyUpEvent { keystroke } = value;
        sdk::KeyUpEvent {
            keystroke: self::keystroke(keystroke),
        }
    }

    pub(crate) fn modifiers_changed(
        value: &kit::ModifiersChangedEvent,
    ) -> sdk::ModifiersChangedEvent {
        let kit::ModifiersChangedEvent {
            modifiers,
            capslock,
        } = value;
        sdk::ModifiersChangedEvent {
            modifiers: self::modifiers(*modifiers),
            capslock: sdk::Capslock { on: capslock.on },
        }
    }

    pub(crate) fn click(value: &kit::ClickEvent) -> sdk::ClickEvent {
        match value {
            kit::ClickEvent::Mouse(kit::MouseClickEvent { down, up }) => {
                sdk::ClickEvent::Mouse(sdk::MouseClickEvent {
                    down: mouse_down(down),
                    up: mouse_up(up),
                })
            }
            kit::ClickEvent::Keyboard(kit::KeyboardClickEvent { button, bounds }) => {
                sdk::ClickEvent::Keyboard(sdk::KeyboardClickEvent {
                    button: same!(kit => sdk, button, KeyboardButton { Enter, Space }),
                    bounds: self::bounds(*bounds),
                })
            }
            kit::ClickEvent::Touch(kit::TouchClickEvent {
                position,
                tap_count,
                long_press,
            }) => sdk::ClickEvent::Touch(sdk::TouchClickEvent {
                position: self::position(*position),
                tap_count: *tap_count,
                long_press: *long_press,
            }),
        }
    }
}
