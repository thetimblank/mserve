# Privacy Policy

Last updated: December 30, 2026 (version 1.0)

## The short version

- mserve runs on your computer. Your servers, worlds, settings and player lists are stored there, not with us.
- There is no mserve account, and mserve has no ads and no usage analytics.
- mserve connects to other services to do its job, for example to download server software. Like any website you visit, each one sees your IP address. They are all listed below.
- If the app hits an unexpected error, it sends an error report to the developer. This is on by default. You can turn it off in Settings > Data & storage.
- Your data is never sold.

## Who this is about

mserve is made and published by the developer behind the GitHub account [thetimblank](https://github.com/thetimblank/mserve). In this policy, "we" and "us" mean that developer. We decide what mserve collects and why, so in legal terms we are the controller of the reports described below.

This policy covers the mserve app from its official [releases page](https://github.com/thetimblank/mserve/releases). A copy built by someone else may behave differently.

## What stays on your computer

mserve stores the following on your computer. None of it is uploaded to us. Parts of it can appear in an error report, as described under "Error reports and feedback".

- **App settings:** your preferences, the list of your servers and networks, and where their folders are.
- **Server folders:** worlds, plugins, logs and settings. mserve adds its own files here, such as `mserve.json` and files whose names start with `.mserve-`. They hold things like your schedules, changes waiting for the next start, and which player an IP ban was for.
- **Player data:** the server software records player names, player IDs (UUIDs), IP addresses, chat and more in its own files and logs. mserve reads some of these to show players and bans.
- **Backups:** copies of your worlds and of server settings, including the operator, whitelist and ban lists. They are kept in the server's folder and removed by the limits you set, unless you lock them.
- **Statistics:** player counts, memory, processor use and speed for each server, without player names. mserve removes them after about 30 days.
- **Passwords and keys:** the remote console (RCON) password in the server's `server.properties`, and the key for your playit.gg account if you connect one. They are stored as plain text, so anyone who can read your files can read them.
- **Downloads:** Java versions and temporary files that mserve downloaded.

On Windows, the app's own data is in the `com.mserve.webapp` folders inside `%APPDATA%` and `%LOCALAPPDATA%`, with temporary files in `%TEMP%\mserve`. On Linux it is in the `com.mserve.webapp` folders inside `~/.local/share` and `~/.config`, with temporary files in `~/.cache/mserve`.

### How to delete it

- **One server:** delete it in mserve, which moves its folder to the recycle bin or trash. Its statistics age out within about 30 days.
- **Settings, server list, statistics and playit.gg key:** use Settings > Data & storage > Clear all data. This does not delete server folders, backups or downloaded Java versions. Automatic error reports and the public IP lookup stay off if you turned them off.
- **Only the playit.gg key:** disconnect the account in Settings > Tunnel. Whichever way you remove the key, your account and tunnels at playit.gg stay until you delete them there.
- **Everything else:** uninstalling does not delete your server folders or the firewall rules you had mserve add. The Windows setup program can delete the app's own data if you tick that box while uninstalling. Otherwise, delete the folders named above by hand.

## Services mserve connects to

Every service below receives your IP address and the time of the request, because that is how the internet works. Most also receive the name and version of the app that is asking. These services are independent of us and handle data under their own privacy policies. We do not receive this data from them. GitHub does show us how many times each mserve release was downloaded, as a total.

### GitHub: updates to mserve

- **When:** automatically, shortly after mserve starts and every few hours while it is open. Also when you check for or install an update. If the app's window fails to load, mserve looks for a newer release and installs it by itself.
- **What it receives:** a request for the newest version. No information about your servers.
- **How to stop it:** there is no switch for this check at the moment.
- [GitHub privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)

### Server software: Mojang, PaperMC, Purpur, BungeeCord, Fabric, Forge and NeoForge

- **When:** automatically each time mserve starts, to look for updates for the kinds of server you have. Also when you choose, download or install server software. The Forge and NeoForge installers download more files by themselves.
- **What they receive:** which software and version is being asked for.
- **How to stop it:** turn off "Check servers for updates on startup" in Settings > Behavior & experience. Downloads happen only when you ask for them.
- [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement), which covers Mojang

### ipify: your public IP address

- **When:** automatically unless you turn it off, when you open a server's Overview, the hosting guide or the help page about addresses. Usually once each time you use the app. mserve needs it to show the address your friends join with.
- **What it receives:** your IP address, which it sends back. mserve shows it to you and does not send it to us.
- **How to stop it:** turn off "Look up my public IP address" in Settings > Data & storage. mserve then can't show your public address, so you have to look it up yourself.
- [ipify website](https://www.ipify.org/)

### Microsoft WebView2 (Windows only)

- **When:** mserve's window is drawn by WebView2, a part of Windows made by Microsoft. If it is missing, the mserve installer downloads it from Microsoft.
- **What it receives:** Microsoft can collect diagnostic data and crash information about WebView2 itself.
- **How to stop it:** you can limit it in the Windows settings for diagnostic data. Microsoft always collects what it calls required data.
- [Microsoft on WebView2 and privacy](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy)

### Modrinth: plugins, mods, datapacks and modpacks

- **When:** only when you open the Modrinth browser or install something from it.
- **What it receives:** your search words and filters, the projects you open, and the files and pictures you load.
- **How to stop it:** don't use the Modrinth browser.
- Some modpacks list files on GitHub or GitLab. Installing one downloads those files from there.
- [Modrinth privacy policy](https://modrinth.com/legal/privacy) and [GitLab privacy statement](https://about.gitlab.com/privacy/)

### Mojang and Microsoft: player names

- **When:** when you add or rename a player by name in the operator, whitelist or ban list, and your server has not seen that player before.
- **What it receives:** the player names you entered. It returns their player IDs.
- **How to stop it:** don't add players by name in these lists.
- [Microsoft privacy statement](https://privacy.microsoft.com/privacystatement)

### Eclipse Adoptium: Java

- **When:** only when you have mserve download Java. The files come from GitHub.
- **What it receives:** the Java version, your operating system and your processor type.
- **How to stop it:** install Java yourself.
- [Eclipse Foundation privacy policy](https://www.eclipse.org/legal/privacy/)

### playit.gg: tunnels

- **When:** only if you connect a playit.gg account. mserve then connects when you link the account and whenever a server with its tunnel on is running.
- **What it receives:** the key for your account, the server's name and its port. The game traffic of players who join through the tunnel passes through playit.gg, which also sees their IP addresses.
- **How to stop it:** turn off the server's tunnel, or disconnect the account in Settings > Tunnel.
- [playit.gg privacy policy](https://playit.gg/privacy-policy)

### Your own router and firewall

- **When:** only when you use automatic port forwarding (UPnP) or have mserve open a port in your firewall.
- **What they receive:** your router gets the port, your computer's local address and the server's name. This stays on your own network.
- **How to stop it:** turn off UPnP for the server. Firewall rules stay until you remove them in your system's firewall settings.

### Links

Links to websites, such as our Discord, open in your browser. That website then handles your visit under its own policy.

### Your Minecraft server and its plugins

The server software, plugins, mods and datapacks you run make their own connections. For example, a server normally checks each player's account with Mojang, and many plugins send statistics to a service called bStats. mserve does not control this and does not see everything they send. Check their own documentation and settings.

## Error reports and feedback

Reports go to [Sentry](https://sentry.io/privacy/), a service run by Functional Software, Inc. that stores and sorts them for us in the United States. Only official builds of mserve, and builds that someone has set up for it, can send reports. Settings > Data & storage says when a build can't.

### Automatic error reports

**When:** when the app's interface hits an unexpected error. This is on by default. Each different error is sent once per run of the app, and at most 20 in one run.

**What is in a report:**

- the error message and where in mserve's code it happened
- the pages and app commands used just before, and the page you were on, which can include the random ID mserve gave a server
- the app version, your operating system and its version, and the browser engine that draws the window
- the time, and technical details about the reporting software

**What mserve removes first:** home folder names, IP addresses, and passwords, secrets and tokens, where mserve recognizes them. This is not perfect. An error message can still contain other text, such as the name of a server, folder or player. mserve does not attach your console output, but an error message can quote a line of it.

**Your IP address:** Sentry sees it while your computer is connected, as every service does. We have set Sentry to remove the IP address and approximate location from error reports when they arrive, so they are not stored with the report.

**How to turn it off:** Settings > Data & storage > Send error reports automatically. It takes effect at once.

### Reports you write

The Feedback page sends a report only when you press the send button, even if automatic reports are off. It contains what you typed, your email address if you enter one, whether it is a bug or feedback, the app version, your operating system, the time, and technical details about the reporting software. mserve replaces home folder names it recognizes. Everything else goes as you wrote it, so please leave out passwords and other people's details. As with every connection, Sentry sees your IP address while the report is sent.

We use your email address only to reply to you.

### How long reports are kept

Sentry keeps reports for up to 90 days, depending on the plan the project uses. After that they can no longer be opened. If we reply to you by email, that conversation is separate from Sentry and can last longer.

## What we never collect

- Your Minecraft or Microsoft password, or payment details
- Your worlds, backups, plugins or server files
- Your console output or your players' chat as a whole. Only a line quoted in an error message, or something you type in a report yourself, can reach us.
- Statistics about how you use mserve
- Advertising IDs. mserve does not track you across other apps or websites.

## Why we may use this data

Privacy laws such as the GDPR ask for a legal reason for each use of personal data:

- **Automatic error reports:** our legitimate interest in finding and fixing errors. You can object at any time by turning them off.
- **Reports you write:** your consent, which you give by sending one. You can withdraw it by asking us to delete the report.
- **Update checks:** our legitimate interest in keeping copies of mserve safe and working.
- **Other connections:** they are needed for the features of the app you use.

We do not use any of this to make automated decisions about you.

## Who else gets this data

We do not sell your personal data, and we do not share it for advertising. This is also our answer to the California rules on "selling" and "sharing". Only Sentry handles reports for us. We would also hand over data if the law required it.

Reports are processed in the United States, where privacy law can differ from yours. Sentry says it takes part in the EU-U.S., UK and Swiss data privacy frameworks, and uses standard contractual clauses where they are needed.

## Your rights

Depending on where you live, for example in the EU, the UK or California, you can ask us:

- for a copy of the personal data we have about you
- to correct or delete it
- to stop or limit using it, or to hand it over in a form you can reuse

You can also object to our use of it, and withdraw consent. Using these rights never makes the app work worse for you.

**How to ask:** send a message from the Feedback page in mserve with your email address, so we can answer. It is the private way to reach us. You can also use the public places listed under "Contact", but don't post private details there.

**Finding your report:** automatic reports carry no name, account or email address, so usually we can't tell which are yours. It helps to tell us when the error happened, what the message said and your app version. For a report you wrote, tell us the email address you used or what you wrote.

If you think we have handled your data wrongly, you can complain to the data protection authority where you live. In the EU, find it on the [list of authorities](https://www.edpb.europa.eu/about-edpb/about-edpb/members_en). In the UK it is the [ICO](https://ico.org.uk/make-a-complaint/).

## Children

mserve is not made for children under 13, and we do not knowingly collect their personal data. If you are younger than 13, or than the age at which you can agree to this yourself where you live (up to 16 in some countries), ask a parent or guardian before you use mserve or send us a report, and leave the email field empty. Parents can ask us to delete a report through the ways listed here.

## If you run a server

You are responsible for your players' data on your server, such as their names, IP addresses and chat. Depending on where you and your players live, you may have to tell them what you store and answer their requests. We have no access to that data and can't do this for you.

## Security

mserve uses encrypted connections (HTTPS) for the web requests it makes to the services above. We keep the data we receive small, and mserve removes private details it recognizes before sending an error report. No system is perfectly safe. Protect your own computer account, because mserve's files are readable to anyone who can use it.

## Changes

If mserve starts to send or store something new, we update this policy and the date at the top. The copy in the app matches the version you have installed. The newest one is [on GitHub](https://github.com/thetimblank/mserve/blob/main/PRIVACY.md), with its history.

## Contact

- The Feedback page in mserve (private)
- [GitHub issues](https://github.com/thetimblank/mserve/issues) (public)
- [Our Discord](https://discord.gg/v9dA5B5qX4) (other members can read what you post)

See also the [Terms of Service](TERMS.md).
