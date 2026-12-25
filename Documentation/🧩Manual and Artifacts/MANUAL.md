# DISCOVERY.Engine — manual

← [Wiki home](../README.md)

## Purpose

The Discovery Engine finds the devices on your bench and network. It shows them on one web page. It starts a plugin when it hears the matching traffic. It removes a device that stops answering.

This repository also builds the image for all plugins, and holds the common program loop (the runner) of each plugin.

## Before you start

- Docker and Docker Compose must be on the computer.
- The MQTT broker must run.
- DockTor must run. The engine asks DockTor to start and stop containers.

## Build and start

1. Go to the root of the APK.audio repository.
2. Build the plugin image:

```bash
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build
```

3. Start the engine with the profile `discovery`:

```bash
COMPOSE_PROFILES=discovery docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d
```

4. Open `http://127.0.0.1:8120/` in a browser.

A node selects its plugins by role. Add profiles such as `l2`, `sound`, `vendors`, `control` or `instruments`. See the role table in the [README](../../README.md).

## The page

The picture shows the page with no engine connected. For this reason it shows `OFFLINE` and zero counts. It shows the tab "What It Is Looking For".

![Discovery Engine status page, tab What It Is Looking For, with no engine connected](../📸Shots/discovery-looking-for.png)

| Part | Meaning |
|---|---|
| Left column | One tab for each kind of finding, with a count |
| Bottom cards | Devices, listeners, plugins, deaths, sweep interval, hosts |
| Sweep Network Now | Removes all trust and then sweeps |
| Auto-Refresh | Reads the status again every 3 seconds |
| Export .ifc | Exports the site as IFC, through the BIM server |

## Find a device

1. Open the page.
2. Select the tab "Discovered Devices".
3. Select a name, an IP address or a MAC address.
4. Read the card of the device.

## Check all devices again

CAUTION: This action marks every device as unverified. Only devices that answer return.

1. Select "Sweep Network Now".
2. Wait for the sweep to end.

## Bring back a dead device

1. Select the tab "Graveyard (Died)".
2. Select the resurrect control of the row.
3. Read the note. The row returns only if the device answers.

## Read the status from a terminal

```bash
curl -s http://127.0.0.1:8120/api/status | jq .
```

## Troubleshooting

| Problem | Cause | Action |
|---|---|---|
| Page shows `OFFLINE` | The engine does not run, or the browser cannot reach port 8120 | Start the engine, then load the page again |
| No plugin starts | DockTor does not run | Start DockTor |
| A container reads "not built" | Its crate did not compile in the image | Read `/usr/local/bin/FAILED` in the container |
| A device disappears | It did not answer in its time limit | Read the Graveyard tab for the cause |
| A serial device has no bus record | The engine lists serial ports but publishes no presence for them | Use the Serial tab |

## Limits

- The page has no password. It listens on all network interfaces. Use it only on a network that you trust.
- The engine sweeps only /24 networks.
- The engine works on Linux. It reads `/proc/net/arp` and `sysfs`.
- The engine holds no Docker socket in a container. Without DockTor it starts no plugin.
