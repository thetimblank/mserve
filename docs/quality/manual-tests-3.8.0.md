# Manual tests for 3.8.0

Run these on the installed pre-release (`3.8.0-1`), not on a dev build. There are seven
lists of about 15 to 30 minutes each. They cover what the automated tests can't: upgrades,
old versions, modpacks, a real game client, and killing things at bad moments. The nightly
run already starts and stops a fresh Vanilla, Paper and Velocity server, so that isn't
repeated here.

You need one Minecraft account and this Windows PC. A second player and Linux are not
covered.

**Rules**

- Use new servers or copies. Never run a list on a server you care about.
- If a step fails, note the list and step number, copy the last console lines, and carry on.
- Do list 1 first: it needs 3.7.0, and the pre-release replaces it.

| List | Covers | Result |
| --- | --- | --- |
| 1 | Upgrading from 3.7.0 | |
| 2 | Newest Paper, Toybox, seamless wake | |
| 3 | Paper 1.12.2 on Java 8 | |
| 4 | Fabric or Forge modpack | |
| 5 | Velocity with two Papers | |
| 6 | Backups, crashes, sleep | |
| 7 | Quitting, updating and shutting down | |

## 1. Upgrading from 3.7.0

Prepare in 3.7.0: a Paper server that has been started once, with a custom message (MOTD),
manual RAM, one extra launch flag, auto restart on, one plugin and one backup. Import a copy
of one of your older servers too. Close 3.7.0 and copy both server folders somewhere safe.

1. [ ] Run the 3.8.0-1 installer over 3.7.0. It opens without the first-run setup, and both servers are listed.
2. [ ] The "What's new" notes for 3.8.0 appear once. Close and reopen the app: they don't come back.
3. [ ] Before starting anything, compare the Paper server's Settings with 3.7.0: RAM, flag, Java, auto restart and message are unchanged.
4. [ ] Start it. It comes online, the plugin loads, and the world is the same one (check your build or coordinates in game).
5. [ ] While it runs, change the RAM and the max players. Both show "Pending". Restart: both are applied and the badge is gone.
6. [ ] Stop it and restore the backup made in 3.7.0. A "Safety · before restore" backup appears, and the server starts with the old world.
7. [ ] Start the imported older server. It comes online, or the app says plainly what is missing (usually Java).
8. [ ] Settings > Check for updates: it says you are up to date, not an error.
9. [ ] When the real 3.8.0 is out: let 3.8.0-1 update itself. It installs, reopens as 3.8.0 and keeps every server. **This is the only real test of the updater, so don't skip it.**

## 2. Newest Paper

Create it with the wizard, in a folder whose name has a space and an accent, such as
`Tést Server`. Use automatic RAM. Join with your own client.

1. [ ] The wizard downloads the jar and finds or downloads the right Java. The first start reaches Online.
2. [ ] Set a message with colors, an emoji and an accent. Restart. The game's server list matches the preview.
3. [ ] Turn the whitelist on and try to join without being on it. You are kicked, and the app offers to whitelist you. Accept, and you can join.
4. [ ] In the Toybox, click the body of a few cards (time, weather, one fun event). Each runs once per click and works in game.
5. [ ] Start a 1 minute countdown that restarts the server, then open another page of the app. The boss bar counts down in game, and the server restarts on time.
6. [ ] Make a custom button with two commands and pin it. It works from the Overview.
7. [ ] Turn on Sleep Mode with a 1 minute idle time and Seamless wake, then restart. Leave the game. It goes to Sleeping, and the server list shows the sleeping message.
8. [ ] Join while it sleeps. You wait on the loading screen, then land in the world. If it takes over about 25 seconds, you get a "rejoin in" message instead, which is fine.
9. [ ] Turn Seamless wake off, stop the server, and open `server.properties` in Notepad. `server-port` is your normal port, and `server-ip` is what it was before.
10. [ ] Turn off RCON in Settings > Telemetry & RCON and restart. The server still starts and stops. The players panel says RCON is off instead of loading forever.

## 3. Paper 1.12.2 on Java 8

Old servers use other commands, Java flags and file encodings, and no automated test starts
one. If 1.12.2 isn't in the wizard, download its jar and add it by hand. Join with a 1.12.2 client.

1. [ ] Create it with automatic RAM. The wizard picks or offers Java 8, not 21.
2. [ ] It starts. There is no "Unrecognized option" or `-Xlog` error in the console.
3. [ ] Set the server to a newer Java by hand and start it. If it fails, the message says Java is the problem. Set it back to Java 8.
4. [ ] Press Serve, then Stop while it is still starting. It ends Offline and does **not** start again by itself.
5. [ ] Set a message with an accent and a color. It shows correctly in the 1.12.2 server list.
6. [ ] Toybox: set the time to day and turn on "Keep items after dying". Both work, and the switch still shows the right value after you reopen the page.
7. [ ] Fun events that need 1.13 can't be run, and the app says why. The console has no "Unknown command" lines.
8. [ ] Start a countdown set to Boss bar. The app says it will use the action bar instead, and it does.
9. [ ] Press Sleep, then refresh the 1.12.2 server list several times. It shows the sleeping message and a ping each time, and refreshing does **not** wake the server.
10. [ ] Join. You get "Waking the server up", and can join once it is Online.

## 4. Modpack

Create a server from a Modrinth modpack in the wizard: choose Modpack, then a Fabric or Forge
pack with 50 or more mods. Join with the same pack.

1. [ ] The install shows progress all the way and ends on "Server created".
2. [ ] It starts. A slow first start stays on Starting, and isn't called crashed or restarted.
3. [ ] The Mods tab lists the mods. Turn one harmless mod off and restart: it isn't loaded. Turn it back on.
4. [ ] Join, and stay for five minutes. Player count, RAM and CPU look right, and the console stays usable.
5. [ ] Break it on purpose: turn off a library mod others need, such as Fabric API. The start fails, the app shows the crash with a useful reason, and it doesn't keep restarting.
6. [ ] Turn the mod back on and start again. It works without any other repair.
7. [ ] Create a named backup with mods included. Delete one mod's jar, then restore. The jar is back and the server starts.
8. [ ] Start a second modpack install, and close the app halfway. Reopen it: there is no half-made server that looks ready, and the same folder can be used again or gives a clear message.

## 5. Velocity with two Papers

The Network tab has never been run with a real proxy, so this is the most important list
after the upgrade. Create a Velocity server, a Paper server called `Lobby` and one called
`Survival`. Start both Papers once and stop them. Note their ports.

1. [ ] Open Velocity's Network tab and press "Set up network". Add Lobby, then Survival. Each dialog says what will change before you confirm.
2. [ ] Press "Start all". All three come online. Join the address the tab shows: you land in Lobby with your own name and skin.
3. [ ] Type `/server survival`. You move there. Type `/server` to see both names.
4. [ ] Try to join Lobby directly on its own port. You can't get in.
5. [ ] While everything runs, drag Survival above Lobby. "Pending" appears and you are told what to restart. Restart it and join again: you land in Survival.
6. [ ] Untick "In try list" for Survival, restart the proxy and join: you land in Lobby. `/server survival` still works.
7. [ ] Change the public port, then press "Restart all". The proxy shows Online (not stuck on Starting), and you can join on the new port only.
8. [ ] Stop everything and take Survival out of the network. Start it by itself and join it directly: it works, with your normal name, skin and inventory. In its `server.properties`, `online-mode` is `true`.
9. [ ] Use "Remove from mserve" on Lobby, then import its folder again. Its config files did not change.
10. [ ] Quick BungeeCord pass: create a BungeeCord server, set up its network with Survival, start both and join. You keep your name and skin. Then use "Delete this network" and check that Survival can be joined directly again.

## 6. Backups, crashes and sleep

Use a small Paper server with auto restart on. Join and place a sign before you start.

**Backups**

1. [ ] Turn on all three automatic backups, with a short timer. Start, wait for the timer, then stop. One backup of each kind appears, also when another page is open.
2. [ ] Create a manual backup and press Serve straight away. The start waits for the backup, then goes ahead.
3. [ ] Break the sign, stop, and restore an older backup. The sign is back. Restore the newest "Safety · before restore" backup: the sign is gone again.
4. [ ] Lock the oldest backup, then set the limit to 2 backups. The locked one is never deleted.
5. [ ] Stop the server. In its folder, make a folder `worlds`, move the `world` folders into it, and add the launch flags `--world-container` and `worlds` on two lines. Start it, make a backup, break the sign, stop and restore. The sign is back, and `worlds` holds the restored world.

**Crashes** (use Task Manager to end the server's Java process)

6. [ ] End Java while the server is Online. It says it will restart shortly, and does.
7. [ ] Do that until it gives up. After three automatic restarts within ten minutes, the next crash leaves it Crashed, with a message that auto restart is paused.
8. [ ] Start it yourself. It works.
9. [ ] End `mserve` itself in Task Manager while the server runs. No Java process is left behind. Reopen the app and start the server: no "port in use" and no world lock error.

**Sleep and ports**

10. [ ] Press Sleep, then Awake straight after. It ends Online, not stuck on Starting.
11. [ ] Give a second server the same port and start it. The app moves it to a free port and shows the new address. The first server is not affected.

**Reporting**

12. [ ] Feedback page: send one bug report. It says it was sent, and it arrives in Sentry without your Windows user name in it.

**Worlds in subfolders**

13. [ ] Stop the server. Copy its `world` folder to `maps/arena` and to `backups/old` inside the server folder. The Worlds tab lists `maps/arena`, and the Backups tab says `backups/` is not backed up. Make a backup, delete `maps/arena`, and restore. `maps/arena` is back, and `backups/old` was not touched.

## 7. Quitting, updating and shutting down

Use the small Paper server from list 6. "Saved" below means: the block you placed is there
after the next start, and the end of the server's `logs/latest.log` (before that start) says
"Stopping server" and that all dimensions are saved. Save your own work in other programs
before steps 6 to 8.

1. [ ] With the server running, close the window. The app warns you and lists the server. Cancel: the server is still Online.
2. [ ] Place a block, close the window again and confirm. A dialog shows the server stopping, then mserve closes by itself. Saved.
3. [ ] Put the app in background mode with the server running, place a block, and choose Quit MSERVE in the tray menu. mserve is gone after a moment. Saved, and no Java process is left.
4. [ ] Turn on the on-close backup, then quit with the server running. The dialog says it is finishing a backup, and the backup is listed after you reopen the app.
5. [ ] Press Restart, then Stop before it is back. It ends Offline and does not start again.
6. [ ] Place a block, put the app in background mode, and choose Restart in the Windows Start menu. If "Saving your Minecraft servers" appears, don't press "Restart anyway". After signing in: saved.
7. [ ] Do the same with Sign out, with the app window open. Saved.
8. [ ] Do the same with Shut down, and cancel it if you get the chance. The server may have stopped and mserve may have closed, which is expected. Saved.
9. [ ] Together with list 1, step 9: let 3.8.0-1 update itself while the server runs. The app asks to stop the servers first, stops them, then installs. Saved.
