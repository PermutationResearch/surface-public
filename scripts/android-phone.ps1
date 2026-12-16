# Start an Android emulator for Surface on Windows, creating it the first time.
#
#   powershell -ExecutionPolicy Bypass -File scripts\android-phone.ps1 [-Name Pixel_A] [-Window] [-Install app.apk]
#
# Needs the SDK's emulator, platform-tools and the android-34 google_apis x86_64
# image. The phone keeps its apps and data between starts.
param(
  [string]$Name = 'Pixel_A',
  [string]$Sdk = $(if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:USERPROFILE 'Android\Sdk' }),
  [int]$MemoryMB = 2560,
  [string]$Install = '',
  [switch]$Window
)
$ErrorActionPreference = 'Stop'
if ($Name -notmatch '^[A-Za-z0-9_.-]+$') { throw 'A name may hold letters, digits, dots, dashes and underscores.' }
$image = 'system-images\android-34\google_apis\x86_64'
$emulator = Join-Path $Sdk 'emulator\emulator.exe'
$adb = Join-Path $Sdk 'platform-tools\adb.exe'
foreach ($need in $emulator, $adb, (Join-Path $Sdk "$image\system.img")) {
  if (-not (Test-Path $need)) { throw "Missing: $need" }
}

$home_ = Join-Path $env:USERPROFILE '.android\avd'
$avd = Join-Path $home_ "$Name.avd"
if (-not (Test-Path (Join-Path $avd 'config.ini'))) {
  New-Item -ItemType Directory -Force $avd | Out-Null
  $ascii = New-Object Text.ASCIIEncoding
  [IO.File]::WriteAllText((Join-Path $home_ "$Name.ini"), "avd.ini.encoding=UTF-8`npath=$avd`npath.rel=avd\$Name.avd`ntarget=android-34`n", $ascii)
  [IO.File]::WriteAllText((Join-Path $avd 'config.ini'), @"
AvdId=$Name
avd.ini.displayname=$Name
avd.ini.encoding=UTF-8
abi.type=x86_64
hw.cpu.arch=x86_64
hw.cpu.ncore=4
hw.ramSize=$MemoryMB
hw.lcd.width=1080
hw.lcd.height=2400
hw.lcd.density=420
hw.gpu.enabled=yes
hw.gpu.mode=host
hw.keyboard=yes
hw.audioInput=no
hw.camera.back=none
hw.camera.front=none
hw.sdCard=no
disk.dataPartition.size=6G
fastboot.forceColdBoot=no
image.sysdir.1=$image\
tag.id=google_apis
tag.display=Google APIs
target=android-34
"@.Replace("`r`n", "`n"), $ascii)
  "Created $Name"
}

$env:ANDROID_HOME = $Sdk
$env:ANDROID_SDK_ROOT = $Sdk
& $adb start-server | Out-Null
$running = { & $adb devices | Where-Object { $_ -match '^(emulator-\d+)\s+device' } | ForEach-Object { $Matches[1] } }
$mine = { & $running | Where-Object { (& $adb -s $_ shell getprop ro.boot.qemu.avd_name) -eq $Name } | Select-Object -First 1 }
if (-not (& $mine)) {
  $options = @('-avd', $Name, '-no-audio', '-no-boot-anim', '-netdelay', 'none', '-netspeed', 'full')
  if (-not $Window) { $options += '-no-window' }
  $log = Join-Path $avd 'emulator.log'
  Start-Process $emulator $options -WindowStyle Hidden -RedirectStandardOutput $log -RedirectStandardError "$log.err" | Out-Null
  "Starting $Name"
}
$serial = $null
for ($i = 0; $i -lt 150 -and -not $serial; $i++) {
  $found = & $mine
  if ($found -and (& $adb -s $found shell getprop sys.boot_completed) -eq '1') { $serial = $found } else { Start-Sleep 2 }
}
if (-not $serial) { throw "$Name did not start within 5 minutes. Its log is in $avd" }
"$Name is ready as $serial"
if ($Install) {
  & $adb -s $serial install -r $Install
  if ($LASTEXITCODE) { throw "Could not install $Install" }
}
