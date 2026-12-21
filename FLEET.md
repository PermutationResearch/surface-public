# Run local Surface scenarios

Use a trusted local Mac account and an APK or IPA you have permission to test. Each job launches a fresh interpreted app, performs scripted taps, and checks visible labels. A batch can run independent test devices concurrently. The runner has no login, messaging, posting, external service, or remote-device features.

## First run

From the Surface checkout, create a tenant folder. The example uses the existing Click Counter APK if you have it locally. It makes no downloads.

```sh
mkdir -p -m 700 var/fleet/demo
cp var/native-releases/Click-Counter-1.0.0.apk var/fleet/demo/counter.apk
cat > var/fleet/demo/jobs.json <<'JSON'
[
  {
    "device": "phone-a",
    "app": "counter.apk",
    "steps": [
      {"assert": "Counter: 0"},
      {"tap": "Increase counter"},
      {"assert": "Counter: 1"}
    ]
  },
  {
    "device": "phone-b",
    "app": "counter.apk",
    "steps": [{"assert": "Counter: 0"}]
  }
]
JSON
python3 -B scripts/surface-fleet.py demo --jobs 2
```

The command prints the pass count and a unique report path under the tenant folder. Exit status 0 means every scenario passed. Status 1 indicates at least one failed job. Status 2 indicates a setup or plan error. Run `python3 -B scripts/test-surface-fleet.py -v` for the checks. The Click Counter integration check skips if its APK is missing.

## Scenario format and limits

- Use `--root DIRECTORY` to change the fleet data directory. The default is `var/fleet`. Keep it separate from the Surface source tree's Python modules.
- A tenant folder contains one `jobs.json` array and its named app packages. Tenant and device names start with a lowercase letter or digit and use up to 48 lowercase letters, digits, hyphens and underscores. Use each device name once per batch.
- Package names are local basenames ending in `.apk` or `.ipa`. Directories, symlinks and packages over 8 MiB are rejected. An app must be supported by Surface's `open_native` interpreter.
- A plan is at most 64 KiB with 1–64 jobs. Each job contains 1–64 steps including at least one assertion. Use exact visible labels of at most 256 characters. A tap uses the first matching visible control, so choose a unique label.
- `--jobs` selects 1–4 workers, default 2. `--timeout` sets a per-attempt wall limit of 1–30 seconds, default 18. Worker CPU time is limited to 12 seconds with a 13-second hard limit. `--retries` allows 0–2 fresh attempts after a timeout or signal crash, default 1. Launch errors, worker setup errors and test failures are final.

## Reading a report

Each device ID is an internal UUID derived from the tenant and device names. Reusing both names gives the same ID across batches. The ID stays in the report. It has no effect on guest or hardware identifiers. App state starts empty on every attempt.

Results include the package digest, status history, elapsed time and completed step count when available. For `assertion-failed` or `step-error`, the next step after the completed steps is the failure. Reports omit UI text and guest error messages. The parent samples `pmset` before and after the batch for Mac power source, battery percentage and recorded thermal or performance warnings. Unavailable readings are null. These are host readings and do not measure individual phones or CPU temperatures.

## Isolation and operating limits

The parent validates paths and reads packages. It pipes each scenario and package to a separate macOS `sandbox-exec` worker with a clean environment and temporary home. The worker profile denies network operations, file writes, process forks and reads under the fleet root. It restricts home-directory file data except for Python and Surface runtime paths. Workers never fall back to running without the profile. A nested sandbox may prevent launch, typically reported as `worker-error` with exit 71.

Run this as a local test tool with trusted operators and builds. Tenant directories separate data under the same Mac user. The operator can access every directory. Host system files outside the restricted paths may still be readable. There is no customer authentication, external tenant access, VM boundary, persistent job queue, background scheduling, physical-device management or crash recovery for the parent itself. Reports and packages remain local until the operator removes them.
