# irori-protocol-tuya

Tuya Wi-Fi presence sensors and plugs, read and switched on the local network, each with its
own local key. **Local only: nothing talks to Tuya's cloud**, so the devices keep working here
with the internet down. Every device shows a **Connection** entity that says so: `Local
(protocol 3.4)`.

## What it does

- **Hears devices** from the broadcasts they make every few seconds, on UDP 6666, 6667 and
  7000. Listening sends nothing. A broadcast doesn't cross into another network (an IoT VLAN),
  and some 3.5 devices stay quiet until asked, so a device can also be given an address.
- **Talks to each device on TCP 6668** in protocol 3.3, 3.4 or 3.5: AES-128 under the device's
  local key (ECB for 3.3 and 3.4, GCM for 3.5). For 3.4 and 3.5, both ends first prove they
  hold the key and agree a fresh session key. The version comes from the broadcast, the
  settings, or by trying each.
- **Keeps one connection per device open.** Many Tuya devices take only one. Changes the device
  pushes (someone walks in) arrive as they happen, a heartbeat goes out every 10 seconds, and
  everything is read again every `poll_seconds` (60 by default) in case a push was missed.
- **Remembers where each device was** and its version, so a quiet device is found again after a
  restart.
- **A device that answers under another key** waits for its key, with the reason. Pairing a
  device again in the Smart Life app gives it a new key; removing it from Home Assistant doesn't.
- **A device that drops its connection** is connected again at once; only a second failure in a
  row marks it unavailable.

## Devices

Locally, a device only gives numbered data points. Which number means what is in Tuya's cloud,
which this never asks, so a device is recognised by what its data points look like, against
the layouts Tuya publishes for each category.

| Device | Recognised by | Entities |
|---|---|---|
| Presence sensor (`hps`) | data point 1 is `presence` or `none` | occupancy (1), closest target distance in cm (9); sensitivity (2), near and far detection in cm (3, 4) as diagnostics |
| Plug (`cz`) | data point 1 is true or false | the relay (1); power in W (19), voltage in V (20), current in A (18); older plugs at 5, 6 and 4 |
| Anything else | | its connection only |

Every data point a device reports that isn't in its row is listed on the Devices page as not
modeled, so nothing is silently dropped. Ids are the Tuya device id, so they survive renaming in
the app and a new address.

## Switching

Only a plug's relay is switched. The command goes down the device's open connection, the device
acknowledges it, and what Irori then shows is what the device reports, never what was asked
for. A device that refuses gives the call an error with its code. Everything else (a presence
sensor's range and sensitivity, a plug's countdown) is read, not changed: set it in the Smart
Life app.

## Setting up: the keys

Each device needs its **device id** and **local key**. Keys are given by hand: the extension
never signs in anywhere to fetch them. The usual way to get them is tinytuya's wizard, run once
on any computer:

1. Make a free account on [platform.tuya.com](https://platform.tuya.com) and create a Cloud
   project, with the data centre your Smart Life account is in.
2. In the project, **Devices → Link App Account**, and scan the code with the Smart Life app.
3. Make sure the project has the **IoT Core** service (a free trial; it only has to last until
   the wizard has run).
4. Run `python -m tinytuya wizard` with the project's Access ID and Secret. It writes
   `devices.json`, with each device's `id`, `key` and `version`.

Then, in Irori, each heard device waits on the Devices page with a **Local key** box: paste its
`key` there. Or put the keys in `secrets.toml` yourself:

```toml
[tuya.keys]
"<device id>" = "<16-character local key>"
```

Keys are secrets: kept in `secrets.toml`, never shown again, never logged.

## Settings

| Setting | What |
|---|---|
| `keys` | Local keys, by device id. Secret. |
| `hosts` | Addresses, by device id, for devices that aren't heard: a private IPv4 address or a local name. |
| `versions` | Protocol versions (`3.3`, `3.4`, `3.5`), by device id, for devices that aren't heard. |
| `poll_seconds` | How often everything is read again, 10 to 3600. 60 by default. |

```toml
# extensions/tuya.toml
[hosts]
"<device id>" = "192.168.1.40"

[versions]
"<device id>" = "3.4"
```

## Home Assistant beside it

Home Assistant's own Tuya integration goes through Tuya's cloud and doesn't connect to the
devices, so it and this extension don't compete. A local integration (LocalTuya, Tuya Local)
does: most devices take only one local connection, so run one or the other for a device.

## Not yet

- Protocols 3.1 and 3.2: heard and logged, not read. Old 3.3 devices with 22-character ids that
  want a different query answer "data unvalid" and stay unreachable.
- Changing a presence sensor's sensitivity and range, a plug's countdown or child lock.
- Devices other than presence sensors and plugs, beyond listing their data points.
- Asking quiet 3.5 devices to announce themselves: give their address instead.

## Credits

The protocol is as [tinytuya](https://github.com/jasonacox/tinytuya) (MIT, Jason Cox) documents
it. No code was copied.
