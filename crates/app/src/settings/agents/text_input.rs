use super::components::with_alpha;
use super::{AgentDefinitionField, AgentDefinitionsState, MAX_WORKFLOW_DESCRIPTION_CHARS};
use crate::app::MultisoulApp;
use crate::settings::typography::{SettingsText, TextRole};
use gpui::{
    div, prelude::*, px, rgba, AppContext, Context, CursorStyle, Entity, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, Subscription, Window,
};
use ui::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use ui::Theme;

#[derive(Clone)]
enum FieldInput {
    Single(Entity<InputState>),
    Multi(Entity<TextareaState>),
}

impl FieldInput {
    fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        match self {
            Self::Single(input) => input.focus_handle(cx),
            Self::Multi(input) => input.focus_handle(cx),
        }
    }
}

struct AgentFieldInputState {
    input: FieldInput,
    _subscription: Subscription,
}

pub(super) fn editable_field(
    theme: Theme,
    state: &AgentDefinitionsState,
    field: AgentDefinitionField,
    label: &'static str,
    window: &mut Window,
    cx: &mut Context<MultisoulApp>,
) -> gpui::Div {
    let (id, min_height) = field_layout(field);
    let editing = state.is_editing(field);
    let mut surface = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .w_full()
        .min_h(px(min_height))
        .px(px(14.0))
        .py(px(10.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(rgba(if editing {
            theme.accent_orange
        } else {
            theme.text_secondary
        }))
        .bg(rgba(with_alpha(theme.text_primary, 0x0a)))
        .settings_font(TextRole::Body)
        .text_color(rgba(theme.text_primary))
        .child(
            div()
                .settings_text(TextRole::Label, theme)
                .when(editing, |this| this.text_color(rgba(theme.accent_orange)))
                .child(label),
        );

    if editing {
        let (input, input_focus) = native_input(state, field, min_height, window, cx);
        surface = surface
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                input_focus.focus(window, cx);
                cx.stop_propagation();
            })
            .child(input);
    } else {
        surface = surface
            .cursor_pointer()
            .hover(move |style| style.bg(rgba(with_alpha(theme.text_primary, 0x14))))
            .tab_index(0)
            .focus(move |style| style.border_color(rgba(theme.accent_orange)))
            .on_click(cx.listener(move |app, event, window, cx| {
                app.on_agent_settings_begin_edit(field, event, window, cx);
            }))
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    app.agent_definitions.begin_edit(field);
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .child(state.row_value(field));
    }

    let counter = (field == AgentDefinitionField::WorkflowDescription).then(|| {
        let length = if editing {
            state.edit_buffer().chars().count()
        } else {
            state.draft().workflow_description.chars().count()
        };
        div()
            .w_full()
            .flex()
            .justify_end()
            .settings_text(TextRole::Caption, theme)
            .child(format!("{length} / {MAX_WORKFLOW_DESCRIPTION_CHARS}"))
    });

    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(surface)
        .children(counter)
}

fn native_input(
    state: &AgentDefinitionsState,
    field: AgentDefinitionField,
    min_height: f32,
    window: &mut Window,
    cx: &mut Context<MultisoulApp>,
) -> (gpui::AnyElement, FocusHandle) {
    let app = cx.weak_entity();
    let initial_value = state.edit_buffer().to_string();
    let placeholder_key = match field {
        AgentDefinitionField::Name => "settings.set_the_agent_name",
        AgentDefinitionField::WorkflowDescription => {
            "settings.describe_the_workflow_this_agent_should_follow"
        }
    };
    let field_state = window.use_keyed_state(
        ("settings-agent-native-input", field_index(field)),
        cx,
        move |window, cx| {
            let (input, subscription) = if field == AgentDefinitionField::WorkflowDescription {
                let entity = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder(ui::i18n::input_placeholder(placeholder_key, window, cx))
                        .default_value(initial_value)
                });
                let sub = cx.subscribe(&entity, move |_, input, event: &InputEvent, cx| {
                    let value = input.read(cx).value().to_string();
                    apply_agent_field_event(&app, field, value, event, cx);
                });
                (FieldInput::Multi(entity), sub)
            } else {
                let entity = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(ui::i18n::input_placeholder(placeholder_key, window, cx))
                        .default_value(initial_value)
                });
                let sub = cx.subscribe(&entity, move |_, input, event: &InputEvent, cx| {
                    let value = input.read(cx).value().to_string();
                    apply_agent_field_event(&app, field, value, event, cx);
                });
                (FieldInput::Single(entity), sub)
            };
            let focus = input.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
            AgentFieldInputState {
                input,
                _subscription: subscription,
            }
        },
    );
    let input = field_state.read(cx).input.clone();
    let focus = input.focus_handle(cx);
    let editor = match &input {
        FieldInput::Multi(entity) => Textarea::new(entity)
            .settings_font(TextRole::Body)
            .appearance(false)
            .h(px((min_height - 20.0 - 15.0 - 4.0).max(20.0)))
            .into_any_element(),
        FieldInput::Single(entity) => Input::new(entity)
            .settings_font(TextRole::Body)
            .appearance(false)
            .into_any_element(),
    };
    (editor, focus)
}

fn apply_agent_field_event(
    app: &gpui::WeakEntity<MultisoulApp>,
    field: AgentDefinitionField,
    value: String,
    event: &InputEvent,
    cx: &mut gpui::App,
) {
    let Some(app) = app.upgrade() else {
        return;
    };
    app.update(cx, |app, cx| match event {
        InputEvent::Change => {
            if app.agent_definitions.replace_edit_buffer(field, value) {
                cx.notify();
            }
        }
        InputEvent::PressEnter { .. } if field == AgentDefinitionField::Name => {
            app.agent_definitions.replace_edit_buffer(field, value);
            if app.agent_definitions.commit_active_edit(field) {
                cx.notify();
            }
        }
        InputEvent::Blur => {
            app.agent_definitions.replace_edit_buffer(field, value);
            if app.agent_definitions.commit_active_edit(field) {
                cx.notify();
            }
        }
        InputEvent::Focus | InputEvent::PressEnter { .. } => {}
    });
}

fn field_layout(field: AgentDefinitionField) -> (&'static str, f32) {
    match field {
        AgentDefinitionField::Name => ("settings-agent-name-input", 42.0),
        AgentDefinitionField::WorkflowDescription => ("settings-agent-workflow-input", 120.0),
    }
}

fn field_index(field: AgentDefinitionField) -> u64 {
    match field {
        AgentDefinitionField::Name => 0,
        AgentDefinitionField::WorkflowDescription => 1,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/agent_text_input_tests.rs"]
mod tests;
