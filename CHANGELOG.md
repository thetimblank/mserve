# Changelog

One section per version, newest first, with simple bullets under New, Improved and
Fixed. A version's section is its GitHub release notes and what mserve shows after
updating, so write what a server owner notices, in plain words.

## 3.8.0

### New

- Toybox tab: change the time, weather and game rules, act on players, and set off fun events. Pin your favorites to the Overview.
- Announcements, countdown timers, scheduled actions and your own custom buttons, which keep running with the server's page closed.
- Seamless wake (optional, for Paper, Purpur and Folia): a player who joins a sleeping server waits on the loading screen, then lands in the world.
- Velocity and BungeeCord proxies have a Network tab: add, remove and order the servers behind them, and MSERVE sets up their configs.
- Ban a player's IP address, and get asked to whitelist someone who tried to join.
- MSERVE checks for updates on its own and shows you what changed.
- Send a bug report or an idea from the Feedback page, without a GitHub account.
- Terms of Service, a Privacy Policy and third-party licenses in Settings. The policy lists what MSERVE stores, what it sends and what you can turn off.
- A switch in Settings to stop MSERVE from looking up your public IP address.

### Improved

- Settings and config files save as you change them. Changes made while a server runs are saved for its next start.
- A server list message editor for every server type, with a closer preview, plus its own message while a server sleeps.
- Add operators, whitelisted and banned players by name.
- Auto RAM learns how much memory each server really needs.
- The new server wizard asks how friends will connect, and no longer downloads the same jar twice.
- Choose where exported worlds go, and turn off MSERVE's use of RCON per server.
- Smoother status animations, clearer Java choices and a safer RAM slider.
- Borders and dividers are the same thickness everywhere.

### Fixed

- Quitting MSERVE lets running servers save and stop first, instead of cutting them off.
- Installing an update on Windows stops running servers safely before it installs.
- Shutting down, restarting or signing out of Windows, or logging out on Linux, saves and stops running servers first.
- Stopping, restarting or sleeping a large server waits up to 5 minutes for it to save, instead of cutting it off after 10 seconds.
- Backups include a world kept in a subfolder, such as a level-name of maps/survival.
- Backups include the worlds a multi-world plugin keeps in subfolders, such as maps/arena. Folders that look like copies are left out, and the Backups tab names them.
- The Datapacks tab follows the world set by a launch option such as --world.
- Worlds kept outside the server folder show in the Worlds tab, and uploads and datapacks go there too.
- Two launch options can have the same value, such as --universe worlds --world worlds.
- Restoring a backup first saves everything it replaces, and uploaded worlds and datapacks land in the right folder.
- Editing server.properties and velocity.toml no longer loses, blanks or invents settings.
- Starting, stopping, sleeping and port conflicts behave more reliably.
- When Stop, Restart, Start or Sleep fails on a server's page or card, it shows what the server is really doing instead of "offline" or "online". On Linux, a Force Kill that isn't allowed says so.
- Paper, Folia and Velocity builds marked as recommended count as stable.
- The right Java is picked, and Forge and NeoForge start their newest installed version.
- Update checks, downloads and firewall setup report problems instead of claiming success.
- A crash, a full disk or a dropped connection no longer leaves a damaged server jar, restored config file, exported world or playit.gg key behind, and a failed download keeps the file it was replacing.
- The server.properties editor saves only the settings you change. Comments, order and anything the server changed in the meantime stay.
- Saving a player list or another config file no longer loses what changed in it while its editor was open. Player list changes are merged. For other files, the changed version is kept as a .bak file.
- When a network edit, or a save while the server runs, replaces a newer version of a config file, that version is now kept as a .bak file and MSERVE tells you.
- A server.properties saved as "UTF-8 with BOM", or with a space after the port, is read by Minecraft the way MSERVE shows it.
- When a config change can't be saved, the reason stays in view. Clearing an operator's level or Velocity's bind address is refused instead of saved.
- The ops.json editor accepts only the operator levels Minecraft has, 0 to 4, and one level written in quotes no longer turns every level into text on save.
- Forge and NeoForge servers use the options in user_jvm_args.txt. The Memory setting still decides the memory.
- The console says when something overrides the Memory setting, and a failed Forge or NeoForge install shows the real error.
- When something overrides the Memory setting, the RAM percentage uses the real limit, and Auto RAM doesn't learn from that run.
- Servers start when a file named by `-XX:VMOptionsFile` picks another garbage collector.
- Importing a copy of a server folder adds it as its own server, and importing a folder you moved updates the listed one.
- Imported Paper, Folia and Purpur servers are offered newer builds.
- Imported Fabric servers keep their loader version, and a newer Fabric loader is offered as an update. A Fabric folder that also holds the vanilla server.jar is imported as Fabric.
- A server starts again after a newer Java download renamed the folder it used.
- Clicking away from an open dropdown in the backup settings closes only the dropdown, not the whole panel.
- A server no longer shows as online when another program is using its port, or as offline when Force Kill didn't work.
- Opening MSERVE while it is already running, for example in the tray, now brings that window forward instead of starting a second MSERVE that manages the same servers.
- Players can see and wake a sleeping server over IPv6 as well as IPv4.
- New proxies on older Velocity versions are checked on the port they really use.
- Color codes, line length and alignment in the server list message editor match what players see.
- Typing past the end of the first line in the message editor's MiniMessage source no longer deletes the second line.
- "Clear all data" also disconnects playit.gg and deletes all server statistics.
- Error text is easier to read in the dark theme.
- A crash or full disk while saving can no longer cut off eula.txt, backup details, the server icon or the add-on list.
- On Linux, MSERVE says when a firewall rule was saved but doesn't apply yet.
- A backup can no longer copy a world while its server is starting up. Automatic backups wait until the start is over.
- Pressing Restart while a server is getting ready to start no longer reports "Restart failed".
