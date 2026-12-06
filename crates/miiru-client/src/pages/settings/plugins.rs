use aikyatchi::{Button, ButtonSize, ButtonType, ButtonVariant, Section};
use leptos::{html, prelude::*};
use miiru_shared::plugins::{AIRPLANE_ID, InstalledPlugin};

use crate::api;

#[derive(Clone, Copy)]
enum Upload {
    Package,
    Model,
}

#[component]
pub(super) fn PluginsPanel(plugins: RwSignal<Vec<InstalledPlugin>>) -> impl IntoView {
    let repository = NodeRef::<html::Input>::new();
    let busy = RwSignal::new(false);
    let confirm_uninstall = RwSignal::new(false);
    let message = RwSignal::new(None::<String>);
    let airplane =
        move || plugins.with(|items| items.iter().find(|item| item.id == AIRPLANE_ID).cloned());

    let run = move |task: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<InstalledPlugin, String>>>,
    >| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        message.set(Some("Working…".to_string()));
        leptos::task::spawn_local(async move {
            match task.await {
                Ok(plugin) => {
                    message.set(Some(if plugin.configured {
                        "Airplane Player is ready. Select it in Settings → Player.".to_string()
                    } else {
                        "Airplane Player installed. Choose a cockpit model to finish setup."
                            .to_string()
                    }));
                    plugins.update(|items| {
                        items.retain(|item| item.id != plugin.id);
                        items.push(plugin);
                    });
                }
                Err(error) => message.set(Some(error)),
            }
            busy.set(false);
        });
    };

    view! {
        <div class="ak-stack">
            <Section title="Install from GitHub">
                <form class="ak-stack" aria-label="Install from GitHub" method="post" action="/api/plugins/github"
                    on:submit=move |event| {
                        event.prevent_default();
                        if let Some(repository) = repository.get() {
                            let url = repository.value();
                            run(Box::pin(async move { api::install_github_plugin(&url).await }));
                        }
                    }
                >
                    <label for="plugin-repository">"GitHub repository URL"</label>
                    <input
                        id="plugin-repository" name="repository" type="url" class="ak-input"
                        node_ref=repository required maxlength="300" autocapitalize="none" spellcheck="false"
                        aria-describedby="plugin-install-help"
                        placeholder="https://github.com/owner/repository"
                    />
                    <p id="plugin-install-help">
                        "Miiru uses miiru-plugin.zip from the latest release. Install plugins from authors you trust. A private repository requires a read token on the Miiru server."
                    </p>
                    <div><Button kind=ButtonType::Submit disabled=busy>"Install from GitHub"</Button></div>
                </form>
            </Section>
            <Section title="Install from file">
                <PluginUpload kind=Upload::Package busy=busy on_upload=Callback::new(move |file: web_sys::File| {
                    run(Box::pin(async move { api::upload_plugin(file, false).await }));
                }) />
            </Section>
            <Section title="Airplane Player">
                {move || airplane().map(|plugin| {
                    let summary = if plugin.configured {
                        format!("Ready · Version {}", plugin.version)
                    } else {
                        format!("Needs configuration · Version {}", plugin.version)
                    };
                    view! {
                        <div class="ak-stack">
                            <p>{summary}</p>
                            <PluginUpload kind=Upload::Model busy=busy on_upload=Callback::new(move |file: web_sys::File| {
                                run(Box::pin(async move { api::upload_plugin(file, true).await }));
                            }) />
                            <div class="ak-cluster">
                                <Show
                                    when=move || confirm_uninstall.get()
                                    fallback=move || view! {
                                        <Button
                                            variant=ButtonVariant::Ghost
                                            size=ButtonSize::Small
                                            disabled=busy
                                            on_press=Callback::new(move |_| confirm_uninstall.set(true))
                                        >
                                            "Uninstall"
                                        </Button>
                                    }
                                >
                                    <Button
                                        variant=ButtonVariant::Danger
                                        size=ButtonSize::Small
                                        disabled=busy
                                        on_press=Callback::new(move |_| {
                                            if busy.get_untracked() {
                                                return;
                                            }
                                            busy.set(true);
                                            message.set(Some("Uninstalling…".to_string()));
                                            leptos::task::spawn_local(async move {
                                                match api::uninstall_plugin(AIRPLANE_ID).await {
                                                    Ok(()) => {
                                                        plugins.update(|items| items.retain(|item| item.id != AIRPLANE_ID));
                                                        message.set(Some("Airplane Player uninstalled.".to_string()));
                                                    }
                                                    Err(err) => message.set(Some(err)),
                                                }
                                                confirm_uninstall.set(false);
                                                busy.set(false);
                                            });
                                        })
                                    >
                                        "Confirm uninstall"
                                    </Button>
                                    <Button
                                        variant=ButtonVariant::Ghost
                                        size=ButtonSize::Small
                                        disabled=busy
                                        on_press=Callback::new(move |_| confirm_uninstall.set(false))
                                    >
                                        "Cancel"
                                    </Button>
                                </Show>
                            </div>
                        </div>
                    }
                }).map(IntoAny::into_any).unwrap_or_else(|| view! { <p>"Airplane Player can be installed above."</p> }.into_any())}
            </Section>
            <div role="status">{move || message.get().unwrap_or_default()}</div>
        </div>
    }
}

#[component]
fn PluginUpload(
    kind: Upload,
    busy: RwSignal<bool>,
    on_upload: Callback<web_sys::File>,
) -> impl IntoView {
    let (name, label, accept, button, action) = match kind {
        Upload::Package => (
            "plugin-package",
            "Plugin package (.zip)",
            ".zip,application/zip",
            "Install package",
            "/api/plugins/package",
        ),
        Upload::Model => (
            "cockpit-model",
            "Cockpit model (.glb)",
            ".glb,model/gltf-binary",
            "Upload cockpit model",
            "/api/plugins/airplane-player/model",
        ),
    };
    let input = NodeRef::<html::Input>::new();
    view! {
        <form class="ak-stack" aria-label=label method="post" action=action
            on:submit=move |event| {
                event.prevent_default();
                if let Some(file) = input.get().and_then(|node| node.files()?.get(0)) {
                    on_upload.run(file);
                }
            }
        >
            <label for=name>{label}</label>
            <input id=name name=name type="file" accept=accept required node_ref=input />
            <div><Button kind=ButtonType::Submit disabled=busy>{button}</Button></div>
        </form>
    }
}
