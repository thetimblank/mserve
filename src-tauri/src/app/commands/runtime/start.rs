//! Starting a server.

use super::heap::{describe_auto_heap, read_auto_ram_inputs, resolve_heap};
use super::launch_args::{
    StartArgs, build_server_start_command, describe_ignored_heap_flags, resolve_server_start,
    split_config_flags,
};
use super::relay_start::{RelayStart, start_relay};
use super::reservation::{
    REAP_WAIT, StartClaim, WakeHandoff, check_start_claim, new_runtime, release_reservation,
    wait_for_supervisor_reap,
};
use super::start_ports::{find_port_holders, resolve_start_port};
use super::tunnel::launch_tunnel;
use super::{
    Processes, ensure_java_executable_exists, provider_is_proxy, resolve_java_executable,
    resolve_server_id,
};
use crate::app::commands::{
    apply_pending_before_launch, follow_renamed_java, launch_upnp, run_blocking,
};
use crate::app::support::{
    AutoRun, GC_LOG_DIR, RconSession, can_bind_port, clean_properties_for_start, commit_lesson,
    emit_output_reader, emit_system_line, ensure_rcon_enabled, estimated_start_secs,
    forget_auto_run, get_runtime_config, isolate_in_own_process_group, kill_child_process_group,
    next_generation, no_window_command, patch_mserve_json, plan_server_files,
    release_child_from_app_lifetime, resolve_bind_host, resolve_listen_ip,
    resolve_telemetry_target, restore_leftover_server_files, server_key, set_server_port,
    spawn_supervisor, tie_child_to_app_lifetime, wait_for_auto_backup, wait_for_port_release,
    wants_wake_relay,
};
use crate::app::support::{follow_generated_proxy_port, refuse_while_quitting};
use crate::app::{LifecycleState, RuntimeState, ServerRuntimeStateEvent};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use tauri::{Emitter, State};

/// The default sleeping-server MOTD, shown in the client server list while a
/// server naps. Shares the canonical string with the config layer.
pub(in crate::app) fn default_sleep_motd() -> String {
    super::super::super::support::DEFAULT_SLEEP_MOTD.to_string()
}

/// Core start routine, shared by the `start_server` command, the restart flow,
/// backend auto-restart (supervisor), and sleep-mode wake (sleep listener).
///
/// Runs in two steps. **Prepare** is everything up to the launch: the backup
/// wait, the pending settings (staged while the last run was up), Java resolution, claiming the key, the port checks (which ignore the
/// server's own wake listener), and the writes to the server's files (a moved
/// port, RCON). **Spawn** starts Java. A sleeping server's wake listener keeps
/// its port through prepare, so a player joining then gets the wake message
/// instead of "Connection refused"; it lets go right before the spawn.
///
/// With seamless wake on, the start also puts the wake relay on the public port
/// (keeping a sleeping run's, so a join it holds gets in) and points the server
/// at an internal loopback port, after the pending settings are applied, so a
/// port staged while the last run was up is the public port this one relays.
pub(in crate::app) fn start_server_internal(
    directory: String,
    java_executable: Option<String>,
    processes: Processes,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let directory_path = PathBuf::from(directory.trim());
    if !directory_path.exists() || !directory_path.is_dir() {
        return Err("Server directory does not exist.".to_string());
    }

    let key = server_key(&directory);
    // Early, before any waiting or file writes; checked again with the claim.
    refuse_while_quitting(&processes)?;
    let known_run = processes
        .lock()
        .map_err(|_| "Runtime lock failed.")?
        .get(&key)
        .map(|runtime| runtime.generation);
    wait_for_auto_backup(&app, &directory)?;
    wait_for_supervisor_reap(&processes, &key, REAP_WAIT);
    // A relayed run mserve never saw end (a crash or a kill) left the server
    // pointed at its old internal port: put the user's values back before
    // anything below reads them.
    // Starting on the old run's files would leave the server unreachable.
    restore_leftover_server_files(&processes, &key, &directory_path).map_err(|err| {
        format!("Could not put back the port settings seamless wake changed. {err}")
    })?;
    // Settings saved while the last run was up apply here, ahead of everything
    // that reads them: mserve.json drives the Java, heap, port and RCON choices
    // below, and server.properties is read by the port checks and the launch.
    apply_pending_before_launch(&app, &directory, &processes);
    // A proxy that was closed before its first run could follow velocity.toml.
    follow_generated_proxy_port(&directory_path);
    let config = get_runtime_config(&directory_path)?;
    let requested_java = java_executable.clone();
    let java_executable = resolve_java_executable(&config, java_executable.as_deref())?;
    let java_executable = follow_renamed_java(&app, java_executable);
    ensure_java_executable_exists(&java_executable)?;
    let (host, configured_port) = resolve_telemetry_target(&config, &directory_path);
    let is_proxy = provider_is_proxy(&config);
    let listen_ip = resolve_listen_ip(&directory_path, config.provider_name(), &host);
    let auto_ram = read_auto_ram_inputs(&directory_path, &config, &java_executable);
    let relay_wanted = !is_proxy && wants_wake_relay(&config);
    let generation = next_generation();

    // Claim the key in the same critical section as the "already running" check,
    // so concurrent starters (this command, a restart thread, auto-restart, a
    // wake) can never both spawn a JVM for one server. A sleeping entry means the
    // wake listener owns the port: this start takes it over and lets go of it
    // right before the spawn (the "wake" path).
    let (wake_handoff, server_port, heap, auto_plan) = {
        let mut guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
        let sleeping_port = match check_start_claim(&processes, &mut guard, &key, known_run)? {
            StartClaim::Clear(sleeping_port) => sleeping_port,
            StartClaim::StartedMeanwhile => return Ok("Server is already starting.".to_string()),
            StartClaim::BackupRunning => {
                // Nothing is claimed yet. Wait for it from the top: the backup can
                // take minutes, and the settings read above may change meanwhile.
                drop(guard);
                return start_server_internal(directory, requested_java, processes, app);
            }
        };

        // Sequential port assignment: if the resolved port is already claimed by
        // another active managed server, step up to the next free port (proxies
        // are refused instead, see `resolve_start_port`). Decided
        // under the same lock that publishes the reservation (which carries the
        // port), so two siblings starting together can't both pick the same one.
        // Runs before the old entry is torn down, so a "no free port" error leaves
        // a sleeping server's wake listener and public access intact.
        let server_port =
            resolve_start_port(&guard, listen_ip, configured_port, &key, is_proxy, |port| {
                can_bind_port(listen_ip, port)
            })?;

        let wake_handoff = match (guard.get_mut(&key), sleeping_port) {
            (Some(existing), Some(port)) => Some(WakeHandoff::take_from(existing, port)),
            (Some(existing), None) => {
                existing.stop_public_access();
                None
            }
            (None, _) => None,
        };

        let mut reservation = new_runtime(
            directory.clone(),
            &key,
            &config,
            host.clone(),
            server_port,
            generation,
            LifecycleState::Starting,
        );
        let (heap, auto_plan) = resolve_heap(&config, auto_ram.as_ref(), &guard, &key);
        // The heap this run may grow to: other auto servers plan around it, and
        // telemetry reports RAM as a percent of it. Corrected below when
        // something overrides it.
        reservation.configured_ram = Some(heap.max_gb);
        reservation.listen_ip = listen_ip;
        reservation.java_executable = Some(java_executable.clone());
        reservation.auto_restart = config.auto_restart;
        reservation.sleep_enabled = config.sleep_enabled && !is_proxy;
        reservation.sleep_idle_minutes = config.sleep_idle_minutes.unwrap_or(15).max(1);
        reservation.sleep_motd = config
            .sleep_motd
            .clone()
            .filter(|motd| !motd.trim().is_empty())
            .unwrap_or_else(default_sleep_motd);
        guard.insert(key.clone(), reservation);
        (wake_handoff, server_port, heap, auto_plan)
    };

    // The rest of prepare: write what this launch needs into the server's files
    // and build the command line. Work that changes those files before a start
    // belongs here, ahead of the RCON provisioning.
    let prepare = || -> Result<(_, _, _), String> {
        let mut heap = heap;
        // The JVM won't start if it can't open the GC log, so its folder must exist.
        if heap.gc_log
            && let Err(err) = std::fs::create_dir_all(directory_path.join(GC_LOG_DIR))
        {
            eprintln!("[Server] No GC log this run, logs folder unavailable: {err}");
            heap.gc_log = false;
        }
        let StartArgs {
            args,
            notes,
            overridden_max_gb,
        } = resolve_server_start(&directory_path, &config, &heap);
        if overridden_max_gb.is_some()
            && let Ok(mut guard) = processes.lock()
            && let Some(runtime) = guard.get_mut(&key)
            && runtime.generation == generation
        {
            runtime.configured_ram = overridden_max_gb;
        }
        // Auto RAM: save what the last run taught and record this one; it
        // removes the last run's GC log so the JVM starts a fresh one.
        match &auto_ram {
            Some(inputs) => {
                // A run with someone else's heap size says nothing about the
                // size auto RAM picked, so nothing is learned from it.
                let this_run = overridden_max_gb
                    .is_none()
                    .then(|| AutoRun::new(heap.max_gb, heap.gc_log));
                if let Some(line) = commit_lesson(&directory_path, &inputs.lesson, this_run) {
                    emit_system_line(&app, &directory, line);
                }
            }
            None => forget_auto_run(&directory_path),
        }
        let command_str =
            build_server_start_command(&directory_path, &config, &java_executable, &heap);
        eprintln!("[Server] Executing: {command_str}");
        if let Some(plan) = &auto_plan {
            emit_system_line(&app, &directory, describe_auto_heap(plan, &heap));
        }
        if let Some(line) = describe_ignored_heap_flags(&split_config_flags(&config).ignored_heap) {
            emit_system_line(&app, &directory, line);
        }
        for line in notes {
            emit_system_line(&app, &directory, line);
        }

        // The server has to read the file the way mserve did above.
        if !is_proxy && let Err(err) = clean_properties_for_start(&directory_path) {
            emit_system_line(&app, &directory, err);
        }

        // Persist a reassigned port so future starts and the frontend stay in sync.
        // Never for proxies: they don't read server.properties (BUG-014).
        if server_port != configured_port && !is_proxy {
            // Port `configured_port` is taken by a sibling, so launching without
            // the new port in server.properties would only collide with it.
            set_server_port(&directory_path, server_port).map_err(|e| {
                format!("Could not move the server to free port {server_port}: {e}")
            })?;
            patch_mserve_json(
                &directory_path,
                &[("telemetry_port", serde_json::json!(server_port))],
            )
            .unwrap_or_else(|e| eprintln!("[Server] Could not patch mserve.json port: {e}"));
        }

        // Provision a reliable RCON channel for non-proxy servers, unless the
        // user turned RCON off for this one.
        let rcon = if is_proxy {
            None
        } else if !config.rcon_enabled() {
            emit_system_line(
                &app,
                &directory,
                "RCON is off for this server (Settings > Telemetry & RCON), so TPS and the players panel are unavailable.",
            );
            None
        } else {
            ensure_rcon_enabled(&directory_path)
                .map_err(|err| {
                    emit_system_line(
                        &app,
                        &directory,
                        format!(
                            "RCON was not set up, so live stats and console commands may not work. {err}"
                        ),
                    );
                })
                .ok()
        };

        // Seamless wake: check the server's files allow it this run. The
        // relay itself comes once the old run's port holders are released.
        let relay_files = if relay_wanted {
            let minecraft_version = config
                .provider
                .as_ref()
                .map_or("", |provider| provider.minecraft_version.as_str());
            let flags = config.custom_flags.as_deref().unwrap_or_default();
            plan_server_files(&directory_path, minecraft_version, flags)
                .map_err(|reason| {
                    emit_system_line(
                        &app,
                        &directory,
                        format!("Seamless wake is off for this run: {reason}"),
                    );
                })
                .ok()
        } else {
            None
        };
        Ok((args, rcon, relay_files))
    };

    let spawn = || -> Result<u16, String> {
        let (args, rcon, relay_files) = prepare()?;
        // The user's server-ip (a relayed run's rewrite comes below).
        let bind_host = resolve_bind_host(&directory_path);

        // A relayed sleeping run keeps its relay (and its tunnel and router
        // forward) when this run relays the same port, so a join it holds gets
        // in. Everything else of the old run is let go of here: wait for the
        // port to free, then start Java right away.
        let mut handoff = wake_handoff;
        let kept = match (&relay_files, handoff.as_mut()) {
            (Some(_), Some(handoff)) => handoff.keep_relay(&bind_host, server_port),
            _ => None,
        };
        if let Some(handoff) = handoff {
            let port = handoff.port;
            handoff.release();
            // A kept relay holds the port on purpose. Otherwise wait even when
            // the handoff held no listener: one being set up as the run went
            // to sleep may still hold it.
            if kept.is_none() {
                wait_for_port_release(&directory_path, port);
            }
        }
        let (kept_relay, mut public_access) =
            kept.map_or((None, None), |(relay, access)| (Some(relay), Some(access)));

        let mut relay_run = relay_files.and_then(|files| {
            let start = RelayStart {
                processes: &processes,
                app: &app,
                key: &key,
                server_id: resolve_server_id(&config, &key),
                directory: &directory_path,
                bind_host: &bind_host,
                public_port: server_port,
                rcon_port: rcon.as_ref().map(|rcon| rcon.port),
                estimate_secs: estimated_start_secs(&directory_path),
            };
            start_relay(&start, files, kept_relay)
                .map_err(|reason| {
                    emit_system_line(
                        &app,
                        &directory,
                        format!("Seamless wake is off for this run: {reason}"),
                    );
                })
                .ok()
        });
        let (keeps_tunnel, keeps_upnp) = public_access.as_ref().map_or((false, false), |access| {
            (access.has_tunnel(), access.has_upnp())
        });

        // The relay picked the server's internal port free itself.
        let port_holders = if relay_run.is_none() {
            find_port_holders(
                &directory_path,
                config.provider_name(),
                listen_ip,
                server_port,
            )
        } else {
            None
        };

        let mut command = no_window_command(&java_executable);
        command
            .args(args)
            .current_dir(&directory_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        isolate_in_own_process_group(&mut command);
        let mut child = command
            .spawn()
            .map_err(|err| format!("Failed to start java process: {err}"))?;

        // Bind the server (and everything it spawns) to mserve's lifetime so an
        // mserve crash or "End task" can never leave an orphaned java process
        // squatting on the port.
        tie_child_to_app_lifetime(&child);

        let stdin = child.stdin.take().map(|stdin| Arc::new(Mutex::new(stdin)));
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let pid = child.id();
        let started_at = chrono::Utc::now();

        // Attach the child to our reservation — unless a stop, force-kill or
        // delete cancelled the start while we were spawning.
        let mut cancelled = Some(child);
        if let Ok(mut guard) = processes.lock()
            && let Some(runtime) = guard.get_mut(&key)
            && runtime.generation == generation
            && !runtime.stop_requested
        {
            runtime.child = cancelled.take();
            runtime.stdin = stdin;
            runtime.pid = Some(pid);
            runtime.started_at = started_at;
            // Behind the relay, mserve reaches the server (RCON too) on loopback.
            if let Some(run) = relay_run.take() {
                run.attach(runtime);
            }
            runtime.rcon = rcon.map(|config| RconSession::new(runtime.host.clone(), config));
            runtime.server_port = server_port;
            runtime.port_holders = port_holders;
            if let Some(access) = public_access.take() {
                access.attach(runtime);
            }
        }
        if let Some(mut child) = cancelled {
            kill_child_process_group(&child);
            let _ = child.kill();
            let _ = child.wait();
            release_child_from_app_lifetime(pid);
            return Err("The start was cancelled.".to_string());
        }

        if let Some(stdout) = stdout {
            emit_output_reader(
                stdout,
                directory.clone(),
                key.clone(),
                "stdout",
                app.clone(),
                processes.clone(),
            );
        }
        if let Some(stderr) = stderr {
            emit_output_reader(
                stderr,
                directory.clone(),
                key.clone(),
                "stderr",
                app.clone(),
                processes.clone(),
            );
        }

        // Bring up the playit tunnel (if enabled) off the start path — it
        // provisions over the network and must not block or fail the server start.
        // A kept relay's tunnel and forward are still up.
        if !keeps_tunnel {
            launch_tunnel(
                app.clone(),
                processes.clone(),
                key.clone(),
                directory.clone(),
                &config,
                server_port,
                generation,
            );
        }
        // Likewise ask the router to forward the port (UPnP), when enabled.
        if !keeps_upnp {
            launch_upnp(
                app.clone(),
                processes.clone(),
                key.clone(),
                directory.clone(),
                config.upnp_enabled,
                server_port,
                generation,
            );
        }

        spawn_supervisor(processes.clone(), app.clone(), key.clone(), generation);

        let _ = app.emit(
            "server-runtime-state",
            ServerRuntimeStateEvent {
                directory: directory.clone(),
                state: LifecycleState::Starting,
                pid: Some(pid),
                started_at: Some(started_at.to_rfc3339()),
                exit_code: None,
                stderr_tail: Vec::new(),
                server_port: Some(server_port),
                stop_requested: false,
            },
        );
        Ok(server_port)
    };

    match spawn() {
        Ok(_) => Ok("Server started.".to_string()),
        Err(err) => {
            release_reservation(&processes, &key, generation, &directory, server_port, &app);
            Err(err)
        }
    }
}

#[tauri::command]
pub(in crate::app) async fn start_server(
    directory: String,
    java_executable: Option<String>,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || start_server_internal(directory, java_executable, processes, app)).await
}

#[tauri::command]
pub(in crate::app) async fn get_server_start_command(
    directory: String,
    java_executable: Option<String>,
    state: State<'_, RuntimeState>,
    app: tauri::AppHandle,
) -> Result<String, String> {
    let processes = state.processes.clone();
    run_blocking(move || {
        let directory_path = PathBuf::from(directory.trim());
        if !directory_path.exists() || !directory_path.is_dir() {
            return Err("Server directory does not exist.".to_string());
        }

        let config = get_runtime_config(&directory_path)?;
        let java_executable = resolve_java_executable(&config, java_executable.as_deref())?;
        let java_executable = follow_renamed_java(&app, java_executable);
        let auto_ram = read_auto_ram_inputs(&directory_path, &config, &java_executable);
        let (heap, _) = {
            let guard = processes.lock().map_err(|_| "Runtime lock failed.")?;
            resolve_heap(&config, auto_ram.as_ref(), &guard, &server_key(&directory))
        };
        Ok(build_server_start_command(
            &directory_path,
            &config,
            &java_executable,
            &heap,
        ))
    })
    .await
}
