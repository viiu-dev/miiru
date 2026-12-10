use aikyatchi::{
    Button, ButtonSize, ButtonVariant, Checkbox, Notice, PickerItem, Section, SegmentedPicker, Tone,
};
use leptos::prelude::*;
use miiru_shared::{AppSettings, McpAccessMode};

use crate::{api, icons::IconCheck};

fn current_origin() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .unwrap_or_else(|| "http://127.0.0.1:3000".to_owned())
}

fn copy_text(text: &str) {
    if let Some(win) = web_sys::window() {
        let clipboard = win.navigator().clipboard();
        let _ = clipboard.write_text(text);
    }
}

#[component]
pub(super) fn McpSettingsPanel(
    settings: RwSignal<AppSettings>,
    saved_settings: RwSignal<AppSettings>,
    on_save: Callback<()>,
) -> impl IntoView {
    let busy = RwSignal::new(false);
    let generated_token = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<Result<String, String>>);
    let copied = RwSignal::new(false);

    let snippet = Memo::new(move |_| {
        let origin = current_origin();
        let has_token = settings.with(|s| s.mcp.token_hash.is_some());
        let token_val = generated_token
            .get()
            .unwrap_or_else(|| "<your-token>".to_owned());
        if has_token {
            format!(
                "{{\n  \"mcpServers\": {{\n    \"miiru\": {{\n      \"url\": \"{origin}/mcp\",\n      \"headers\": {{ \"Authorization\": \"Bearer {token_val}\" }}\n    }}\n  }}\n}}"
            )
        } else {
            format!(
                "{{\n  \"mcpServers\": {{\n    \"miiru\": {{\n      \"url\": \"{origin}/mcp\"\n    }}\n  }}\n}}"
            )
        }
    });

    view! {
        <div class="ak-stack">
            <Section title="MCP">
                <div class="ak-stack">
                    <Checkbox
                        label="Enable MCP server"
                        checked=Signal::derive(move || settings.get().mcp.enabled)
                        on_change=Callback::new(move |checked| {
                            settings.update(|s| s.mcp.enabled = checked);
                        })
                    />

                    <Show when=move || settings.get().mcp.enabled>
                        <div class="ak-stack" style="gap: 12px;">
                            <SegmentedPicker
                                name="mcp-access-mode"
                                label="Access mode"
                                show_label=true
                                size=ButtonSize::Small
                                items=vec![
                                    PickerItem::new("read_only", "Read-only"),
                                    PickerItem::new("read_write", "Read & Write"),
                                ]
                                selected=Signal::derive(move || {
                                    settings.get().mcp.access_mode.key().to_owned()
                                })
                                on_change=Callback::new(move |key: String| {
                                    settings.update(|s| {
                                        s.mcp.access_mode = McpAccessMode::from_key(&key);
                                    });
                                })
                            />

                            <div class="ak-stack" style="gap: 6px;">
                                <span class="miiru-muted-note">
                                    {move || match settings.with(|s| s.mcp.token_prefix.clone()) {
                                        Some(prefix) => format!("Bearer token active ({prefix}…)"),
                                        None => "Bearer token: none (local open)".to_owned(),
                                    }}
                                </span>
                                <div class="ak-cluster">
                                    <Button
                                        size=ButtonSize::Small
                                        variant=ButtonVariant::Secondary
                                        disabled=Signal::derive(move || busy.get())
                                        on_press=Callback::new(move |_| {
                                            busy.set(true);
                                            notice.set(None);
                                            leptos::task::spawn_local(async move {
                                                match api::generate_mcp_token().await {
                                                    Ok((token, prefix)) => {
                                                        generated_token.try_set(Some(token));
                                                        if let Ok(fresh) = api::fetch_settings().await {
                                                            saved_settings.try_set(fresh.clone());
                                                            settings.try_update(|s| {
                                                                s.mcp.token_hash = fresh.mcp.token_hash;
                                                                s.mcp.token_prefix = Some(prefix);
                                                            });
                                                        }
                                                        notice.try_set(Some(Ok("Token generated.".to_owned())));
                                                    }
                                                    Err(err) => {
                                                        notice.try_set(Some(Err(err)));
                                                    }
                                                }
                                                busy.try_set(false);
                                            });
                                        })
                                    >
                                        {move || if settings.with(|s| s.mcp.token_hash.is_some()) { "Rotate token" } else { "Generate token" }}
                                    </Button>
                                    <Show when=move || settings.with(|s| s.mcp.token_hash.is_some())>
                                        <Button
                                            size=ButtonSize::Small
                                            variant=ButtonVariant::Ghost
                                            disabled=Signal::derive(move || busy.get())
                                            on_press=Callback::new(move |_| {
                                                busy.set(true);
                                                notice.set(None);
                                                leptos::task::spawn_local(async move {
                                                    match api::revoke_mcp_token().await {
                                                        Ok(()) => {
                                                            generated_token.try_set(None);
                                                            settings.try_update(|s| {
                                                                s.mcp.token_hash = None;
                                                                s.mcp.token_prefix = None;
                                                            });
                                                            saved_settings.try_update(|s| {
                                                                s.mcp.token_hash = None;
                                                                s.mcp.token_prefix = None;
                                                            });
                                                            notice.try_set(Some(Ok("Token revoked.".to_owned())));
                                                        }
                                                        Err(err) => {
                                                            notice.try_set(Some(Err(err)));
                                                        }
                                                    }
                                                    busy.try_set(false);
                                                });
                                            })
                                        >
                                            "Revoke token"
                                        </Button>
                                    </Show>
                                </div>
                            </div>

                            {move || generated_token.get().map(|tok| {
                                let tok_copy = tok.clone();
                                view! {
                                    <Notice tone=Tone::Info>
                                        <div class="ak-cluster" style="justify-content: space-between; align-items: center;">
                                            <code style="word-break: break-all;">{tok}</code>
                                            <Button
                                                size=ButtonSize::Small
                                                variant=ButtonVariant::Ghost
                                                on_press=Callback::new(move |_| copy_text(&tok_copy))
                                            >
                                                "Copy"
                                            </Button>
                                        </div>
                                    </Notice>
                                }
                            })}

                            <div class="ak-stack" style="gap: 6px;">
                                <div class="ak-cluster" style="justify-content: space-between; align-items: center;">
                                    <span class="miiru-muted-note">"Client config (HTTP or `miiru mcp` stdio)"</span>
                                    <Button
                                        size=ButtonSize::Small
                                        variant=ButtonVariant::Ghost
                                        on_press=Callback::new(move |_| {
                                            copy_text(&snippet.get_untracked());
                                            copied.set(true);
                                        })
                                    >
                                        {move || if copied.get() { "Copied" } else { "Copy config" }}
                                    </Button>
                                </div>
                                <pre class="grammar-formation" style="margin: 0;"><code>{move || snippet.get()}</code></pre>
                                <span class="miiru-muted-note">
                                    "In Read & Write mode, MCP clients can also import grammar directly from books, markdown notes, or external lists using "
                                    <code>"import_grammar"</code>
                                    " and "
                                    <code>"import_grammar_book_text"</code>
                                    "."
                                </span>
                            </div>
                        </div>
                    </Show>

                    <div class="ak-cluster">
                        <Button
                            variant=ButtonVariant::Primary
                            on_press=Callback::new(move |_| on_save.run(()))
                        >
                            <IconCheck size=15 />
                            <span>"Save MCP Settings"</span>
                        </Button>
                    </div>

                    {move || notice.get().map(|status| match status {
                        Ok(msg) => view! { <Notice tone=Tone::Success announce=true>{msg}</Notice> },
                        Err(msg) => view! { <Notice tone=Tone::Danger announce=true>{msg}</Notice> },
                    })}
                </div>
            </Section>
        </div>
    }
}
