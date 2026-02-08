use futures::StreamExt;
use gloo_net::websocket::{futures::WebSocket, Message};
use gloo_storage::{LocalStorage, Storage};
use leptos::{ev::SubmitEvent, html::Input, prelude::*};
use mch_core::{
    ConsoleLineEvent, CreateAdminRequest, CreateServerRequest, LoaderKind, LoginRequest,
    MetricPoint, ServerDetails, ServerSummary, ServerType, VersionsResponse, WsServerEvent,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;

use super::api;

const KEY_TOKEN: &str = "mch_token";
const KEY_THEME: &str = "mch_theme";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Route {
    Bootstrap,
    Login,
    Dashboard,
    Server(i64),
}

#[component]
pub fn App() -> impl IntoView {
    let route = RwSignal::new(current_route());
    let token = RwSignal::new(LocalStorage::get::<String>(KEY_TOKEN).ok());
    let theme = RwSignal::new(
        LocalStorage::get::<String>(KEY_THEME).unwrap_or_else(|_| "light".to_string()),
    );
    let error = RwSignal::new(String::new());

    create_effect(move |_| {
        let class = if theme.get() == "dark" {
            "theme-dark"
        } else {
            "theme-light"
        };
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(body) = doc.body() {
                body.set_class_name(class);
            }
        }
    });

    let initialize = move || {
        let route = route;
        let token = token;
        let error = error;
        spawn_local(async move {
            match api::bootstrap_status().await {
                Ok(status) if status.needs_admin => route.set(Route::Bootstrap),
                Ok(_) => {
                    if let Some(tok) = token.get() {
                        match api::session(&tok).await {
                            Ok(_) => route.set(Route::Dashboard),
                            Err(_) => {
                                token.set(None);
                                LocalStorage::delete(KEY_TOKEN);
                                route.set(Route::Login);
                            }
                        }
                    } else {
                        route.set(Route::Login);
                    }
                }
                Err(e) => error.set(format!("bootstrap check failed: {e}")),
            }
        });
    };

    initialize();

    view! {
        <style>{theme_css()}</style>
        <div class="shell">
            <header class="topbar">
                <div class="brand" on:click=move |_| route.set(Route::Dashboard)>"mch"</div>
                <div class="toolbar">
                    <button class="btn ghost" on:click=move |_| {
                        let next = if theme.get() == "dark" { "light" } else { "dark" };
                        theme.set(next.to_string());
                        let _ = LocalStorage::set(KEY_THEME, next);
                    }>
                        {move || if theme.get() == "dark" { "Light" } else { "Dark" }}
                    </button>
                    <Show when=move || token.get().is_some()>
                        <button class="btn ghost" on:click=move |_| {
                            token.set(None);
                            LocalStorage::delete(KEY_TOKEN);
                            route.set(Route::Login);
                        }>"Logout"</button>
                    </Show>
                </div>
            </header>

            <main class="page">
                <Show when=move || !error.get().is_empty()>
                    <div class="banner error">{move || error.get()}</div>
                </Show>

                {move || match route.get() {
                    Route::Bootstrap => view! { <BootstrapPage route=route token=token error=error/> }.into_any(),
                    Route::Login => view! { <LoginPage route=route token=token error=error/> }.into_any(),
                    Route::Dashboard => view! { <DashboardPage route=route token=token error=error/> }.into_any(),
                    Route::Server(id) => view! { <ServerPage route=route token=token server_id=id error=error/> }.into_any(),
                }}
            </main>
        </div>
    }
}

#[component]
fn BootstrapPage(
    route: RwSignal<Route>,
    token: RwSignal<Option<String>>,
    error: RwSignal<String>,
) -> impl IntoView {
    let username_ref = NodeRef::<Input>::new();
    let password_ref = NodeRef::<Input>::new();
    let busy = RwSignal::new(false);

    let on_submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        let username = username_ref.get().map(|n| n.value()).unwrap_or_default();
        let password = password_ref.get().map(|n| n.value()).unwrap_or_default();
        busy.set(true);
        error.set(String::new());

        spawn_local(async move {
            let result = api::create_admin(CreateAdminRequest {
                username: username.clone(),
                password: password.clone(),
            })
            .await;
            match result {
                Ok(_) => match api::login(LoginRequest { username, password }).await {
                    Ok(resp) => {
                        let _ = LocalStorage::set(KEY_TOKEN, resp.token.clone());
                        token.set(Some(resp.token));
                        route.set(Route::Dashboard);
                    }
                    Err(e) => error.set(e),
                },
                Err(e) => error.set(e),
            }
            busy.set(false);
        });
    };

    view! {
        <section class="card narrow">
            <h2>"Create Admin"</h2>
            <p>"First launch detected. Create the administrator account to unlock the dashboard."</p>
            <form on:submit=on_submit class="stack">
                <label>"Username"<input node_ref=username_ref required=true minlength="3"/></label>
                <label>"Password"<input node_ref=password_ref type="password" required=true minlength="8"/></label>
                <button class="btn primary" disabled=move || busy.get()>{move || if busy.get() { "Creating..." } else { "Create Admin" }}</button>
            </form>
        </section>
    }
}

#[component]
fn LoginPage(
    route: RwSignal<Route>,
    token: RwSignal<Option<String>>,
    error: RwSignal<String>,
) -> impl IntoView {
    let username_ref = NodeRef::<Input>::new();
    let password_ref = NodeRef::<Input>::new();
    let busy = RwSignal::new(false);

    let on_submit = move |ev: SubmitEvent| {
        ev.prevent_default();
        let username = username_ref.get().map(|n| n.value()).unwrap_or_default();
        let password = password_ref.get().map(|n| n.value()).unwrap_or_default();
        busy.set(true);
        error.set(String::new());

        spawn_local(async move {
            match api::login(LoginRequest { username, password }).await {
                Ok(resp) => {
                    let _ = LocalStorage::set(KEY_TOKEN, resp.token.clone());
                    token.set(Some(resp.token));
                    route.set(Route::Dashboard);
                }
                Err(e) => error.set(e),
            }
            busy.set(false);
        });
    };

    view! {
        <section class="card narrow">
            <h2>"Login"</h2>
            <form on:submit=on_submit class="stack">
                <label>"Username"<input node_ref=username_ref required=true/></label>
                <label>"Password"<input node_ref=password_ref type="password" required=true/></label>
                <button class="btn primary" disabled=move || busy.get()>{move || if busy.get() { "Signing in..." } else { "Sign In" }}</button>
            </form>
        </section>
    }
}

#[component]
fn DashboardPage(
    route: RwSignal<Route>,
    token: RwSignal<Option<String>>,
    error: RwSignal<String>,
) -> impl IntoView {
    let servers = RwSignal::new(Vec::<ServerSummary>::new());
    let versions = RwSignal::new(None::<VersionsResponse>);
    let busy = RwSignal::new(false);

    let name_ref = NodeRef::<Input>::new();
    let min_mem_ref = NodeRef::<Input>::new();
    let max_mem_ref = NodeRef::<Input>::new();
    let java_path_ref = NodeRef::<Input>::new();
    let jvm_args_ref = NodeRef::<Input>::new();
    let modpack_source_ref = NodeRef::<Input>::new();
    let modpack_zip_ref = NodeRef::<Input>::new();

    let server_type = RwSignal::new(ServerType::Vanilla);
    let mc_version = RwSignal::new("1.21.1".to_string());
    let loader = RwSignal::new(Some(LoaderKind::Fabric));
    let loader_version = RwSignal::new(String::new());
    let modpack_source_mode = RwSignal::new("link".to_string());

    let refresh = move || {
        let token = token.get();
        if let Some(token) = token {
            let servers_sig = servers;
            let versions_sig = versions;
            let error = error;
            spawn_local(async move {
                match api::list_servers(&token).await {
                    Ok(resp) => servers_sig.set(resp.servers),
                    Err(e) => error.set(e),
                }
                if versions_sig.get().is_none() {
                    if let Ok(v) = api::catalog_versions().await {
                        versions_sig.set(Some(v));
                    }
                }
            });
        }
    };
    refresh();

    let on_create = move |ev: SubmitEvent| {
        ev.prevent_default();
        let Some(token) = token.get() else {
            route.set(Route::Login);
            return;
        };

        let name = name_ref.get().map(|n| n.value()).unwrap_or_default();
        let selected_type = server_type.get();
        let selected_source_mode = modpack_source_mode.get();
        let source_link = modpack_source_ref
            .get()
            .map(|n| n.value())
            .unwrap_or_default()
            .trim()
            .to_string();
        let selected_file = modpack_zip_ref
            .get()
            .and_then(|input| input.files())
            .and_then(|files| files.get(0));

        if selected_type == ServerType::Modpack {
            if selected_source_mode == "link" && source_link.is_empty() {
                error.set("Modpack source link is required".to_string());
                return;
            }
            if selected_source_mode == "zip" && selected_file.is_none() {
                error.set("Select a ZIP/MRPACK file for modpack setup".to_string());
                return;
            }
        }

        let min_mem_mb = min_mem_ref
            .get()
            .map(|n| n.value().parse::<i64>().unwrap_or(1024))
            .unwrap_or(1024);
        let max_mem_mb = max_mem_ref
            .get()
            .map(|n| n.value().parse::<i64>().unwrap_or(2048))
            .unwrap_or(2048);
        let java_path = java_path_ref
            .get()
            .map(|n| n.value())
            .filter(|s| !s.trim().is_empty());
        let jvm_args = jvm_args_ref
            .get()
            .map(|n| n.value())
            .filter(|s| !s.trim().is_empty());

        busy.set(true);
        error.set(String::new());

        let req = CreateServerRequest {
            name,
            server_type: selected_type,
            mc_version: if selected_type == ServerType::Modpack {
                String::new()
            } else {
                mc_version.get()
            },
            loader: if selected_type == ServerType::Modded {
                loader.get()
            } else {
                None
            },
            loader_version: if selected_type == ServerType::Modded {
                Some(loader_version.get())
            } else {
                None
            },
            java_path,
            min_mem_mb,
            max_mem_mb,
            jvm_args,
            eula_accepted: true,
        };

        let route = route;
        let servers_sig = servers;
        let install_source_link = source_link.clone();
        spawn_local(async move {
            match api::create_server(&token, req).await {
                Ok(server) => {
                    if selected_type == ServerType::Modpack {
                        let install_result = if selected_source_mode == "zip" {
                            match selected_file {
                                Some(file) => api::import_zip_file(&token, server.id, file).await,
                                None => Err("Missing archive file".to_string()),
                            }
                        } else if looks_like_pack_url(&install_source_link) {
                            api::import_zip_url(&token, server.id, install_source_link.clone())
                                .await
                        } else if install_source_link
                            .to_ascii_lowercase()
                            .contains("curseforge.com")
                        {
                            api::fetch_curseforge(&token, server.id, install_source_link.clone())
                                .await
                        } else {
                            api::fetch_modrinth(
                                &token,
                                server.id,
                                mch_core::ModrinthResolveRequest {
                                    project: install_source_link.clone(),
                                    minecraft_version: None,
                                    loader: None,
                                },
                            )
                            .await
                        };

                        if let Err(e) = install_result {
                            error.set(format!("Server created but modpack setup failed: {e}"));
                        }
                    }

                    let mut all = servers_sig.get();
                    all.insert(
                        0,
                        ServerSummary {
                            id: server.id,
                            name: server.name,
                            server_type: server.server_type,
                            mc_version: server.mc_version,
                            server_port: server.server_port,
                            loader: server.loader,
                            loader_version: server.loader_version,
                            state: server.state,
                            public_connect_addr: server.public_connect_addr,
                            created_at: server.created_at,
                        },
                    );
                    servers_sig.set(all);
                    route.set(Route::Server(server.id));
                }
                Err(e) => error.set(e),
            }
            busy.set(false);
        });
    };

    let loader_versions = move || {
        let Some(cat) = versions.get() else {
            return Vec::new();
        };
        cat.loaders
            .into_iter()
            .filter(|entry| {
                entry.minecraft_version == mc_version.get() && Some(entry.loader) == loader.get()
            })
            .flat_map(|entry| entry.loader_versions)
            .collect::<Vec<_>>()
    };

    view! {
        <div class="grid two">
            <section class="card">
                <h2>"Servers"</h2>
                <div class="server-list">
                    <For
                        each=move || servers.get().into_iter()
                        key=|s| s.id
                        children=move |s| {
                            view! {
                                <button class="list-item" on:click=move |_| route.set(Route::Server(s.id))>
                                    <strong>{s.name}</strong>
                                    <span>{format!("{} {} | port {}", s.server_type, s.mc_version, s.server_port)}</span>
                                    <span class="muted">{format!("Public: {}", s.public_connect_addr.clone().unwrap_or_else(|| "-".to_string()))}</span>
                                    <span class="pill">{format!("{:?}", s.state)}</span>
                                </button>
                            }
                        }
                    />
                </div>
            </section>

            <section class="card">
                <h2>"Create Server"</h2>
                <form class="stack" on:submit=on_create>
                    <label>"Name"<input node_ref=name_ref required=true/></label>
                    <label>
                        "Type"
                        <select on:change=move |ev| {
                            let value = event_target_value(&ev);
                            let ty = match value.as_str() {
                                "vanilla" => ServerType::Vanilla,
                                "spigot" => ServerType::Spigot,
                                "paper" => ServerType::Paper,
                                "modpack" => ServerType::Modpack,
                                _ => ServerType::Modded,
                            };
                            server_type.set(ty);
                        }>
                            <option value="vanilla">"Vanilla"</option>
                            <option value="spigot">"Spigot"</option>
                            <option value="paper">"Paper"</option>
                            <option value="modded">"Modded"</option>
                            <option value="modpack">"Modpack"</option>
                        </select>
                    </label>
                    <Show when=move || server_type.get() != ServerType::Modpack>
                        <label>
                            "Minecraft Version"
                            <select on:change=move |ev| mc_version.set(event_target_value(&ev))>
                                <For each=move || versions.get().map(|v| v.minecraft).unwrap_or_default().into_iter() key=|v| v.clone() children=move |v| view!{<option value=v.clone()>{v.clone()}</option>}/>
                            </select>
                        </label>
                    </Show>

                    <Show when=move || server_type.get() == ServerType::Modpack>
                        <label>
                            "Modpack Source"
                            <select on:change=move |ev| modpack_source_mode.set(event_target_value(&ev))>
                                <option value="link">"Link (Modrinth / CurseForge / ZIP or MRPACK URL)"</option>
                                <option value="zip">"ZIP/MRPACK Upload"</option>
                            </select>
                        </label>
                        <Show when=move || modpack_source_mode.get() == "link">
                            <label>
                                "Link"
                                <input node_ref=modpack_source_ref placeholder="https://..."/>
                            </label>
                        </Show>
                        <Show when=move || modpack_source_mode.get() == "zip">
                            <label>
                                "ZIP/MRPACK File"
                                <input
                                    node_ref=modpack_zip_ref
                                    type="file"
                                    accept=".zip,.mrpack,application/zip,application/x-modrinth-modpack+zip"
                                />
                            </label>
                        </Show>
                    </Show>

                    <Show when=move || server_type.get() == ServerType::Modded>
                        <label>
                            "Loader"
                            <select on:change=move |ev| {
                                let l = match event_target_value(&ev).as_str() {
                                    "fabric" => LoaderKind::Fabric,
                                    "forge" => LoaderKind::Forge,
                                    "neoforge" => LoaderKind::NeoForge,
                                    _ => LoaderKind::Quilt,
                                };
                                loader.set(Some(l));
                            }>
                                <option value="fabric">"Fabric"</option>
                                <option value="forge">"Forge"</option>
                                <option value="neoforge">"NeoForge"</option>
                                <option value="quilt">"Quilt"</option>
                            </select>
                        </label>

                        <label>
                            "Loader Version"
                            <select on:change=move |ev| loader_version.set(event_target_value(&ev))>
                                <For each=loader_versions key=|v| v.clone() children=move |v| view!{<option value=v.clone()>{v.clone()}</option>}/>
                            </select>
                        </label>
                    </Show>

                    <label>"Min RAM (MB)"<input node_ref=min_mem_ref type="number" value="1024"/></label>
                    <label>"Max RAM (MB)"<input node_ref=max_mem_ref type="number" value="2048"/></label>
                    <label>"Java Path (optional)"<input node_ref=java_path_ref placeholder=move || java_hint(&mc_version.get())/></label>
                    <label>"JVM Args"<input node_ref=jvm_args_ref placeholder="-XX:+UseG1GC"/></label>
                    <button class="btn primary" disabled=move || busy.get()>{move || if busy.get() { "Creating..." } else { "Create" }}</button>
                </form>
            </section>
        </div>
    }
}

#[component]
fn ServerPage(
    route: RwSignal<Route>,
    token: RwSignal<Option<String>>,
    server_id: i64,
    error: RwSignal<String>,
) -> impl IntoView {
    let server = RwSignal::new(None::<ServerDetails>);
    let console = RwSignal::new(Vec::<ConsoleLineEvent>::new());
    let command_ref = NodeRef::<Input>::new();
    let filter = RwSignal::new("ALL".to_string());
    let metrics = RwSignal::new(Vec::<MetricPoint>::new());
    let graph_metric = RwSignal::new("players".to_string());
    let config_text = RwSignal::new(String::new());
    let info = RwSignal::new(String::new());
    let config_saving = RwSignal::new(false);
    let delete_busy = RwSignal::new(false);

    let load = move || {
        let Some(token) = token.get() else {
            route.set(Route::Login);
            return;
        };
        let server_sig = server;
        let metrics_sig = metrics;
        let config_sig = config_text;
        let error = error;
        let info = info;

        let token_for_http = token.clone();
        spawn_local(async move {
            match api::get_server(&token_for_http, server_id).await {
                Ok(s) => server_sig.set(Some(s)),
                Err(e) => error.set(e),
            }
            match api::metrics(&token_for_http, server_id, 120).await {
                Ok(points) => metrics_sig.set(points),
                Err(e) => error.set(e),
            }
            match api::get_server_properties(&token_for_http, server_id).await {
                Ok(content) => config_sig.set(content),
                Err(e) => error.set(e),
            }
            info.set(String::new());
        });

        connect_ws(token, server_id, console, metrics, server, error);
    };
    load();

    let action = move |act: &'static str| {
        let Some(token) = token.get() else {
            return;
        };
        spawn_local(async move {
            if let Err(e) = api::server_action(&token, server_id, act).await {
                error.set(e);
            } else {
                info.set(format!("{act} requested"));
            }
        });
    };

    let send_cmd = move |ev: SubmitEvent| {
        ev.prevent_default();
        let Some(token) = token.get() else {
            return;
        };
        let cmd = command_ref.get().map(|v| v.value()).unwrap_or_default();
        if cmd.trim().is_empty() {
            return;
        }

        if let Some(input) = command_ref.get() {
            input.set_value("");
        }

        spawn_local(async move {
            if let Err(e) = api::send_command(&token, server_id, cmd).await {
                error.set(e);
            } else {
                info.set("command sent".to_string());
            }
        });
    };

    let save_config = move |ev: SubmitEvent| {
        ev.prevent_default();
        let Some(token) = token.get() else {
            route.set(Route::Login);
            return;
        };

        config_saving.set(true);
        let body = config_text.get();
        spawn_local(async move {
            match api::update_server_properties(&token, server_id, body).await {
                Ok(resp) => info.set(resp.message),
                Err(e) => error.set(e),
            }
            config_saving.set(false);
        });
    };

    let delete_server = move |_| {
        let Some(token) = token.get() else {
            route.set(Route::Login);
            return;
        };

        let confirmed = web_sys::window()
            .and_then(|w| {
                w.confirm_with_message(
                    "Delete this server and all associated files (including backups)?",
                )
                .ok()
            })
            .unwrap_or(false);
        if !confirmed {
            return;
        }

        delete_busy.set(true);
        spawn_local(async move {
            match api::delete_server(&token, server_id).await {
                Ok(_) => route.set(Route::Dashboard),
                Err(e) => {
                    delete_busy.set(false);
                    error.set(e);
                }
            }
        });
    };

    let filtered_console = move || {
        let selected = filter.get();
        console
            .get()
            .into_iter()
            .filter(|l| selected == "ALL" || l.level == selected)
            .collect::<Vec<_>>()
    };

    view! {
        <div class="stack gap-lg">
            <button class="btn ghost" on:click=move |_| route.set(Route::Dashboard)>"<- Back"</button>
            <Show when=move || !info.get().is_empty()>
                <div class="banner info">{move || info.get()}</div>
            </Show>
            <section class="card">
                <Show when=move || server.get().is_some() fallback=move || view!{<p>"Loading server..."</p>}>
                    {move || {
                        let s = server.get().unwrap();
                        let last = metrics.get().last().cloned();
                        let mem = last.as_ref().and_then(|m| m.mem_used_mb).unwrap_or(0);
                        view! {
                            <div class="stats-row">
                                <div>
                                    <strong>{s.name}</strong>
                                    <div class="muted">{format!("{} {} | port {}", s.server_type, s.mc_version, s.server_port)}</div>
                                    <div class="muted">{format!("Public: {}", s.public_connect_addr.clone().unwrap_or_else(|| "-".to_string()))}</div>
                                </div>
                                <div><span class="pill">{format!("{:?}", s.state)}</span></div>
                                <div>{format!("Players: {}", last.as_ref().and_then(|m| m.players).unwrap_or(0))}</div>
                                <div>{format!("CPU: {:.1}%", last.as_ref().and_then(|m| m.cpu_pct).unwrap_or(0.0))}</div>
                                <div>{format!("RAM: {}", format_mem_readable(mem))}</div>
                                <div>{format!("TPS/MSPT: {:.2} / {:.2}", last.as_ref().and_then(|m| m.tps).unwrap_or(0.0), last.as_ref().and_then(|m| m.mspt).unwrap_or(0.0))}</div>
                            </div>
                        }
                    }}
                </Show>
                <div class="toolbar wrap">
                    <button class="btn primary" on:click=move |_| action("start")>"Start"</button>
                    <button class="btn" on:click=move |_| action("stop")>"Stop"</button>
                    <button class="btn" on:click=move |_| action("restart")>"Restart"</button>
                    <button class="btn danger" on:click=move |_| action("kill")>"Kill"</button>
                </div>
                <div class="toolbar chart-toolbar">
                    <label class="inline-field">
                        "Graph"
                        <select on:change=move |ev| graph_metric.set(event_target_value(&ev))>
                            <option value="players">"Players"</option>
                            <option value="memory">"Memory (MB)"</option>
                            <option value="cpu">"CPU (%)"</option>
                            <option value="tps">"TPS"</option>
                            <option value="mspt">"MSPT"</option>
                        </select>
                    </label>
                    <span class="muted">
                        {move || {
                            let metric = graph_metric.get();
                            let latest = metrics.get().last().map(|p| format_metric_value(p, &metric)).unwrap_or_else(|| "-".to_string());
                            format!("{} (auto-scaled): {}", metric_label(&metric), latest)
                        }}
                    </span>
                </div>
                <svg width="100%" height="120" viewBox="0 0 600 120" class="chart">
                    {move || {
                        let metric = graph_metric.get();
                        render_metric_polyline_by_metric(metrics.get(), &metric, metric_color(&metric))
                    }}
                </svg>
            </section>

            <section class="card">
                <div class="toolbar">
                    <h3>"Live Console"</h3>
                    <select on:change=move |ev| filter.set(event_target_value(&ev))>
                        <option value="ALL">"ALL"</option>
                        <option value="INFO">"INFO"</option>
                        <option value="WARN">"WARN"</option>
                        <option value="ERROR">"ERROR"</option>
                    </select>
                </div>
                <div class="console">
                    <For
                        each=filtered_console
                        key=|line| format!("{}-{}", line.ts.timestamp_millis(), line.line)
                        children=move |line| view! {
                            <div class=format!("line {}", line.level.to_lowercase())>
                                <span class="muted">{line.ts.format("%H:%M:%S").to_string()}</span>
                                <span>{format!("[{}] {}", line.level, line.line)}</span>
                            </div>
                        }
                    />
                </div>
                <form on:submit=send_cmd class="toolbar">
                    <input node_ref=command_ref class="grow" placeholder="Type command, e.g. say hello"/>
                    <button class="btn primary">"Send"</button>
                </form>
            </section>

            <section class="card">
                <h3>"Server Config (server.properties)"</h3>
                <form class="stack" on:submit=save_config>
                    <textarea
                        class="config-editor"
                        rows="14"
                        prop:value=move || config_text.get()
                        on:input=move |ev| config_text.set(event_target_value(&ev))
                        placeholder="motd=My Server&#10;max-players=20&#10;..."
                    ></textarea>
                    <div class="toolbar wrap">
                        <button class="btn primary" disabled=move || config_saving.get()>
                            {move || if config_saving.get() { "Saving..." } else { "Save Config" }}
                        </button>
                        <span class="muted">
                            "Changes apply on next restart unless the server reloads properties at runtime."
                        </span>
                    </div>
                </form>
            </section>

            <section class="card">
                <h3>"Danger Zone"</h3>
                <p class="muted">
                    "Delete this server, its world/files, and its backups. This cannot be undone."
                </p>
                <button class="btn danger" on:click=delete_server disabled=move || delete_busy.get()>
                    {move || if delete_busy.get() { "Deleting..." } else { "Delete Server" }}
                </button>
            </section>
        </div>
    }
}

fn connect_ws(
    token: String,
    server_id: i64,
    console: RwSignal<Vec<ConsoleLineEvent>>,
    metrics: RwSignal<Vec<MetricPoint>>,
    server: RwSignal<Option<ServerDetails>>,
    error: RwSignal<String>,
) {
    let url = websocket_url(server_id, &token);
    spawn_local(async move {
        let Ok(ws) = WebSocket::open(&url) else {
            error.set("websocket connect failed".to_string());
            return;
        };
        let (_write, mut read) = ws.split();

        while let Some(item) = read.next().await {
            match item {
                Ok(Message::Text(text)) => match serde_json::from_str::<WsServerEvent>(&text) {
                    Ok(WsServerEvent::ConsoleLine(line)) => {
                        let mut lines = console.get();
                        lines.push(line);
                        if lines.len() > 1000 {
                            let keep_from = lines.len() - 1000;
                            lines = lines.split_off(keep_from);
                        }
                        console.set(lines);
                    }
                    Ok(WsServerEvent::Metrics(point)) => {
                        let mut series = metrics.get();
                        series.push(point);
                        if series.len() > 3000 {
                            let keep_from = series.len() - 3000;
                            series = series.split_off(keep_from);
                        }
                        metrics.set(series);
                    }
                    Ok(WsServerEvent::Snapshot(details)) => server.set(Some(details)),
                    Ok(WsServerEvent::StateChange(state)) => {
                        if let Some(mut s) = server.get() {
                            s.state = state.state;
                            server.set(Some(s));
                        }
                    }
                    Ok(WsServerEvent::Error(e)) => error.set(e),
                    Err(e) => error.set(format!("ws decode error: {e}")),
                },
                Ok(_) => {}
                Err(e) => {
                    error.set(format!("websocket error: {e}"));
                    break;
                }
            }
        }
    });
}

fn websocket_url(server_id: i64, token: &str) -> String {
    let window = web_sys::window().expect("window");
    let location = window.location();
    let protocol = location.protocol().unwrap_or_else(|_| "http:".to_string());
    let host = location
        .host()
        .unwrap_or_else(|_| "127.0.0.1:3030".to_string());
    let ws_scheme = if protocol.starts_with("https") {
        "wss"
    } else {
        "ws"
    };
    format!("{ws_scheme}://{host}/api/ws/servers/{server_id}?token={token}")
}

fn current_route() -> Route {
    let path = web_sys::window()
        .and_then(|w| w.location().pathname().ok())
        .unwrap_or_else(|| "/".to_string());

    if path.starts_with("/server/") {
        if let Ok(id) = path.trim_start_matches("/server/").parse::<i64>() {
            return Route::Server(id);
        }
    }
    match path.as_str() {
        "/bootstrap" => Route::Bootstrap,
        "/login" => Route::Login,
        "/dashboard" | "/" => Route::Dashboard,
        _ => Route::Dashboard,
    }
}

fn event_target_value(ev: &web_sys::Event) -> String {
    ev.target()
        .and_then(|t| {
            t.dyn_into::<web_sys::HtmlInputElement>()
                .ok()
                .map(|e| e.value())
        })
        .or_else(|| {
            ev.target().and_then(|t| {
                t.dyn_into::<web_sys::HtmlTextAreaElement>()
                    .ok()
                    .map(|e| e.value())
            })
        })
        .or_else(|| {
            ev.target().and_then(|t| {
                t.dyn_into::<web_sys::HtmlSelectElement>()
                    .ok()
                    .map(|e| e.value())
            })
        })
        .unwrap_or_default()
}

fn looks_like_pack_url(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    lower.ends_with(".zip")
        || lower.contains(".zip?")
        || lower.ends_with(".mrpack")
        || lower.contains(".mrpack?")
        || (lower.contains("download") && lower.contains("file"))
}

fn java_hint(mc_version: &str) -> String {
    let major = mc_version
        .split('.')
        .nth(1)
        .and_then(|x| x.parse::<u32>().ok())
        .unwrap_or(20);
    if major >= 20 {
        "Recommended: Java 21".to_string()
    } else {
        "Recommended: Java 17".to_string()
    }
}

fn normalize_mem_mb(raw_mb: i64) -> f32 {
    if raw_mb > 262_144 {
        // Backward compatibility for points collected before memory unit fix.
        raw_mb as f32 / 1024.0
    } else {
        raw_mb as f32
    }
}

fn format_mem_readable(raw_mb: i64) -> String {
    let mb = normalize_mem_mb(raw_mb);
    if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{:.0} MB", mb)
    }
}

fn metric_value(point: &MetricPoint, metric: &str) -> f32 {
    match metric {
        "players" => point.players.unwrap_or(0) as f32,
        "memory" => normalize_mem_mb(point.mem_used_mb.unwrap_or(0)),
        "cpu" => point.cpu_pct.unwrap_or(0.0),
        "tps" => point.tps.unwrap_or(0.0),
        "mspt" => point.mspt.unwrap_or(0.0),
        _ => 0.0,
    }
}

fn metric_label(metric: &str) -> &'static str {
    match metric {
        "players" => "Players",
        "memory" => "Memory",
        "cpu" => "CPU",
        "tps" => "TPS",
        "mspt" => "MSPT",
        _ => "Metric",
    }
}

fn metric_color(metric: &str) -> &'static str {
    match metric {
        "players" => "#335f45",
        "memory" => "#8b5e3c",
        "cpu" => "#476f8a",
        "tps" => "#3f6b9a",
        "mspt" => "#8f5a9d",
        _ => "#335f45",
    }
}

fn format_metric_value(point: &MetricPoint, metric: &str) -> String {
    match metric {
        "players" => format!("{}", point.players.unwrap_or(0)),
        "memory" => format_mem_readable(point.mem_used_mb.unwrap_or(0)),
        "cpu" => format!("{:.1}%", point.cpu_pct.unwrap_or(0.0)),
        "tps" => format!("{:.2}", point.tps.unwrap_or(0.0)),
        "mspt" => format!("{:.2} ms", point.mspt.unwrap_or(0.0)),
        _ => "-".to_string(),
    }
}

fn render_metric_polyline_by_metric(
    series: Vec<MetricPoint>,
    metric: &str,
    color: &'static str,
) -> leptos::prelude::AnyView {
    if series.is_empty() {
        return view! { <polyline points="" fill="none" stroke=color stroke-width="2"/> }
            .into_any();
    }
    let values: Vec<f32> = series.iter().map(|m| metric_value(m, metric)).collect();
    let max = values.iter().copied().fold(1.0, f32::max);
    let len = values.len().max(2) as f32;

    let mut points = String::new();
    for (idx, value) in values.iter().enumerate() {
        let x = (idx as f32 / (len - 1.0)) * 600.0;
        let y = 110.0 - ((*value / max) * 100.0);
        points.push_str(&format!("{x:.2},{y:.2} "));
    }

    view! { <polyline points=points fill="none" stroke=color stroke-width="2"/> }.into_any()
}

fn theme_css() -> &'static str {
    r#"
:root {
  --bg: #efe7d2;
  --panel: #f8f3e6;
  --ink: #1f3327;
  --muted: #5b675d;
  --accent: #2f5a43;
  --accent-2: #8b5e3c;
  --danger: #8f2d2d;
  --line: #d5c9ad;
  --shadow: 0 10px 24px rgba(42, 56, 42, 0.12);
}
.theme-dark {
  --bg: #1f2522;
  --panel: #2d3531;
  --ink: #ecf1ed;
  --muted: #b5c0b9;
  --accent: #84b693;
  --accent-2: #d4a37e;
  --danger: #ee7d7d;
  --line: #45534d;
  --shadow: 0 12px 28px rgba(0, 0, 0, 0.4);
}
* { box-sizing: border-box; }
body {
  margin: 0;
  background: radial-gradient(circle at 20% 0%, rgba(95, 128, 92, 0.18), transparent 35%), var(--bg);
  color: var(--ink);
  font-family: "IBM Plex Sans", "Public Sans", "Trebuchet MS", sans-serif;
}
.shell { min-height: 100vh; }
.topbar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 0.8rem 1rem;
  border-bottom: 1px solid var(--line);
  background: color-mix(in srgb, var(--panel) 92%, transparent);
  position: sticky;
  top: 0;
  z-index: 10;
}
.brand { font-weight: 800; letter-spacing: 0.06em; cursor: pointer; }
.page { padding: 1rem; max-width: 1280px; margin: 0 auto; }
.card {
  background: var(--panel);
  border: 1px solid var(--line);
  border-radius: 14px;
  box-shadow: var(--shadow);
  padding: 1rem;
}
.narrow { max-width: 480px; margin: 2rem auto; }
.grid.two { display: grid; grid-template-columns: 1.2fr 1fr; gap: 1rem; }
@media (max-width: 980px) { .grid.two { grid-template-columns: 1fr; } }
.stack { display: flex; flex-direction: column; gap: 0.8rem; }
.gap-lg { gap: 1rem; }
.toolbar { display: flex; gap: 0.5rem; align-items: center; }
.chart-toolbar { margin: 0.5rem 0; }
.inline-field { display: flex; flex-direction: row; align-items: center; gap: 0.5rem; }
.wrap { flex-wrap: wrap; }
.grow { flex: 1; }
label { display: flex; flex-direction: column; gap: 0.35rem; font-size: 0.95rem; }
input, select, textarea, button {
  border-radius: 10px;
  border: 1px solid var(--line);
  background: white;
  color: #1f2e26;
  padding: 0.55rem 0.65rem;
}
.theme-dark input, .theme-dark select, .theme-dark textarea { background: #f6f9f7; }
.config-editor {
  resize: vertical;
  min-height: 220px;
  font-family: "IBM Plex Mono", "Fira Code", monospace;
}
.btn { cursor: pointer; font-weight: 600; }
.btn.primary { background: var(--accent); color: #fff; border-color: var(--accent); }
.btn.ghost { background: transparent; color: var(--ink); }
.btn.danger { background: var(--danger); color: #fff; border-color: var(--danger); }
.server-list { display: flex; flex-direction: column; gap: 0.5rem; }
.list-item {
  display: grid;
  grid-template-columns: 1.4fr 1fr auto;
  gap: 0.5rem;
  align-items: center;
  text-align: left;
  background: transparent;
}
.pill {
  display: inline-block;
  padding: 0.2rem 0.45rem;
  border-radius: 999px;
  background: color-mix(in srgb, var(--accent) 15%, transparent);
  border: 1px solid color-mix(in srgb, var(--accent) 32%, transparent);
}
.banner.error {
  background: color-mix(in srgb, var(--danger) 14%, transparent);
  border: 1px solid color-mix(in srgb, var(--danger) 40%, transparent);
  border-radius: 10px;
  padding: 0.55rem 0.7rem;
  margin-bottom: 0.8rem;
}
.banner.info {
  background: color-mix(in srgb, var(--accent) 14%, transparent);
  border: 1px solid color-mix(in srgb, var(--accent) 40%, transparent);
  border-radius: 10px;
  padding: 0.55rem 0.7rem;
  margin-top: 0.6rem;
}
.stats-row {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 0.7rem;
  margin-bottom: 0.75rem;
}
.muted { color: var(--muted); font-size: 0.85rem; }
.console {
  max-height: 360px;
  overflow: auto;
  border: 1px solid var(--line);
  border-radius: 10px;
  padding: 0.6rem;
  background: #111814;
  color: #d7f0d8;
  font-family: "IBM Plex Mono", "Fira Code", monospace;
}
.line { display: grid; grid-template-columns: auto 1fr; gap: 0.6rem; padding: 0.08rem 0; }
.line.warn { color: #ffda8a; }
.line.error { color: #ff9a9a; }
.chart {
  border-radius: 10px;
  background: color-mix(in srgb, var(--panel) 72%, transparent);
  border: 1px solid var(--line);
}
"#
}
