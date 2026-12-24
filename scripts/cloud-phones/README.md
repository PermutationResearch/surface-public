# Phones on a rented server

For phones on E2B, which Surface starts and stops by itself, see **Cloud phones** in the [main README](../../README.md). `e2b-relay.js` here belongs to those.

A plan to find out what a cloud phone costs before selling one: run Android phones in containers on one rented Linux server, drive them from Surface and `surface agent` on this computer, and measure how many fit and what a phone-hour costs. None of it has been run yet. Nothing here rents anything: the server is yours to choose and pay for.

## Why containers

Android's emulator needs the processor's virtualization, which many cloud machines do not pass on. Three ways around it, from the projects' own documentation:

| Way | Needs | Notes |
| --- | --- | --- |
| [Redroid](https://github.com/remote-android/redroid-doc): Android in a Docker container | A Linux kernel with binder and ashmem or memfd. No virtualization. | Images for Android 8.1 to 16, on x86_64 and arm64. "You can boot many instances in Linux host." No Google Play in the images. |
| [Cuttlefish](https://source.android.com/docs/devices/cuttlefish/get-started): Google's Android for servers | KVM on the host, so nested virtualization on a cloud machine. | AOSP builds, no Google Play. |
| The emulator Surface already uses | KVM, so a bare-metal server or nested virtualization. | No change to Surface. On Google Cloud, nested virtualization works on Intel machines other than E2, and "might experience a 10% or greater decrease in performance" ([Google's page](https://docs.cloud.google.com/compute/docs/instances/nested-virtualization/overview)). |

The scripts use Redroid: it needs the least from the server and should pack the most phones on one.

## Steps

1. Rent an Ubuntu server, x86_64 or arm64, with 16 GB or more of memory. An arm64 server runs Android's arm apps without translation.
2. On the server, as root: `./host-setup.sh`. It installs Docker and adb and loads the kernel modules.
3. On the server: `./phones.sh start 4`. Each phone gets 2 GB and 2 cores (`PHONE_MEMORY`, `PHONE_CPUS`) and Android 14 (`REDROID_IMAGE`). adb listens on the server only, as Redroid's README asks. It waits until all are up and says how long each took.
4. On this computer: `./tunnel.sh user@server 4`. The phones show up in `adb devices`, in Surface and to `surface agent`, which gives them to customers as with any phone.
5. Run real tasks on them, then on the server `./measure.sh` for each phone's start time, memory and processor use.
6. Raise the count until tasks slow down or a phone fails to start. That count is what fits.
7. `./phones.sh stop` stops every phone and wipes its data.

## The cost sheet

Fill it in from step 6 and the server's price.

| | Value |
| --- | --- |
| Server price per hour | |
| Phones that fit, working at once | |
| **Phone-hour, the server's share** = price ÷ phones | |
| Claude per task, by API key: (input tokens × $4 + output tokens × $20) ÷ 1,000,000 for Opus 5.5 | about $0.07 to $0.13 for today's test tasks |
| Small vision models, if a GPU server is shared | its price per hour ÷ phones it serves |
| **Price** = phone-hour + per-task cost + your margin | |

Today's Settings tasks used 13,000 to 23,000 input tokens and 1,100 to 1,900 output tokens each. Customers' tasks must run on an API key, not a Claude subscription.

## Open questions

- Whether Surface's fast screen reader runs inside a Redroid phone as it does on the emulator. If not, Surface falls back to Android's own, slower one.
- How much memory a Redroid phone uses with an app open. Redroid's documentation gives no figure.
- Video over the tunnel: Surface's live view of a phone in another country will lag. A Surface on the server, behind HTTPS, may be needed.
- Google Play: not in these images. Adding it to phones you rent out has licensing limits; plain Android has none.
- What customers may not do: no hiding that the phones are automated, no getting past checks that a human is there, no mass actions across accounts. Put it in the terms.
