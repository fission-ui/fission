use super::*;
use fission_widgets::{Select, SelectItem};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Preferences {
    language: String,
    email_updates: bool,
}

impl Action for Preferences {
    fn static_id() -> ActionId {
        ActionId::from_name("server-renderer:test-preferences")
    }
}

#[derive(Debug, Default)]
struct PreferencesState(Option<Preferences>);

impl GlobalState for PreferencesState {}

fn save_preferences(
    state: &mut PreferencesState,
    preferences: Preferences,
    _ctx: &mut ReducerContext<PreferencesState>,
) {
    state.0 = Some(preferences);
}

#[derive(Clone)]
struct PreferencesPage {
    custom_submit_role: bool,
    duplicate_submit: bool,
}

impl From<PreferencesPage> for Widget {
    fn from(page: PreferencesPage) -> Self {
        let (ctx, view) = fission_core::build::current::<PreferencesState>();
        let submit = ctx.bind(
            Preferences::default(),
            save_preferences as Handler<PreferencesState, Preferences>,
        );
        let submit_button = |custom_role: bool| -> Widget {
            Button {
                child: Some(Text::new("Save preferences").into()),
                on_press: Some(submit.clone()),
                semantics: custom_role.then(|| fission_ir::Semantics {
                    role: Role::MenuItem,
                    ..Default::default()
                }),
                ..Default::default()
            }
            .form_id("preferences")
            .into()
        };
        let mut children = vec![
            Select {
                selected_label: Some("English".into()),
                items: [("English", "en"), ("Français", "fr")]
                    .into_iter()
                    .map(|(label, value)| SelectItem {
                        label: label.into(),
                        icon: None,
                        on_select: TestAction.into(),
                        semantics_identifier: None,
                        form_value: Some(value.into()),
                    })
                    .collect(),
                on_toggle: Some(TestAction.into()),
                name: Some("language".into()),
                form_id: Some("preferences".into()),
                form_value: Some("en".into()),
                ..Default::default()
            }
            .into(),
            Checkbox {
                on_toggle: Some(TestAction.into()),
                label: Some("Email updates".into()),
                ..Default::default()
            }
            .name("email_updates")
            .form_id("preferences")
            .into(),
            submit_button(page.custom_submit_role),
        ];
        if page.duplicate_submit {
            children.push(submit_button(false));
        }
        if let Some(preferences) = view.state().0.as_ref() {
            children.push(
                Text::new(format!(
                    "Saved {} with email updates: {}",
                    preferences.language, preferences.email_updates
                ))
                .into(),
            );
        }
        Column {
            children,
            ..Default::default()
        }
        .into()
    }
}

fn preferences_renderer(custom_submit_role: bool, duplicate_submit: bool) -> ServerRenderer {
    let schema = ServerFormSchema::new("preferences")
        .field(ServerFormField::text("language").required())
        .field(ServerFormField::boolean("email_updates"));
    ServerRenderer::new(
        FissionServerApp::new("Test")
            .form_action::<Preferences, Preferences, _>(schema, |fields| fields)
            .server_route_widget::<PreferencesState, _>(
                "/preferences",
                "Preferences",
                None,
                PreferencesPage {
                    custom_submit_role,
                    duplicate_submit,
                },
            ),
    )
}

#[test]
fn named_widgets_contribute_values_without_claiming_signed_submit_identity() {
    for custom_submit_role in [false, true] {
        let renderer = preferences_renderer(custom_submit_role, false);
        let html = renderer
            .handle(ServerRequest::get("/preferences"))
            .unwrap()
            .body_string();
        let select = html
            .split_once("<select ")
            .unwrap()
            .1
            .split_once('>')
            .unwrap()
            .0;
        assert!(select.contains("name=\"language\""));
        assert!(select.contains("form=\"preferences\""));
        assert!(html.split("<input ").any(|rest| {
            let tag = rest.split_once('>').unwrap().0;
            tag.contains("type=\"checkbox\"")
                && tag.contains("name=\"email_updates\"")
                && tag.contains("form=\"preferences\"")
        }));
        assert_eq!(html.matches("method=\"post\"").count(), 1);
        assert_eq!(html.matches("id=\"preferences\"").count(), 1);
        assert_eq!(html.matches("name=\"token\"").count(), 1);
        assert_eq!(html.contains("role=\"menuitem\""), custom_submit_role);

        let token = html
            .split_once("name=\"token\" value=\"")
            .unwrap()
            .1
            .split_once('"')
            .unwrap()
            .0;
        let body = form_urlencoded::Serializer::new(String::new())
            .append_pair("token", token)
            .append_pair("language", "fr")
            .append_pair("email_updates", "on")
            .finish();
        let mut request = ServerRequest::post("/preferences", body);
        request.headers.insert(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        );
        let response = renderer.handle(request).unwrap();
        assert_eq!(response.status, 200);
        assert!(response
            .body_string()
            .contains("Saved fr with email updates: true"));
    }
}

#[test]
fn two_actual_submit_actions_cannot_claim_the_same_form_id() {
    let error = preferences_renderer(false, true)
        .handle(ServerRequest::get("/preferences"))
        .unwrap_err();
    assert!(error
        .to_string()
        .contains("belongs to more than one submit action"));
}
