#!/usr/bin/env bash
# Zwei getrennte Testtöne in einer eigenen PipeWire-Instanz, ohne Hardware.
set -euo pipefail
if [[ -z "${1:-}" ]]; then
    bin=$(cargo test -p tonfeder-kern --test gespraech_ton --no-run --message-format=json |
        python3 -c 'import json,sys; print(next(d["executable"] for d in map(json.loads,sys.stdin) if d.get("executable") and d.get("target",{}).get("name")=="gespraech_ton"))')
else
    bin=$1
fi
export bin
XDG_RUNTIME_DIR=$(mktemp -d)
export XDG_RUNTIME_DIR
trap 'rm -rf -- "$XDG_RUNTIME_DIR"' EXIT
export PIPEWIRE_RUNTIME_DIR="$XDG_RUNTIME_DIR" HOME="$XDG_RUNTIME_DIR" XDG_CONFIG_HOME="$XDG_RUNTIME_DIR/config" TONFEDER_DATEN="$XDG_RUNTIME_DIR/daten"
mkdir -p "$XDG_CONFIG_HOME/wireplumber/wireplumber.conf.d"
echo 'wireplumber.profiles = { main = { monitor.alsa = disabled monitor.alsa-midi = disabled monitor.bluez = disabled monitor.v4l2 = disabled monitor.libcamera = disabled } }' > "$XDG_CONFIG_HOME/wireplumber/wireplumber.conf.d/90-test.conf"
dbus-run-session -- bash -eu <<'INNER'
mkdir -p "$HOME/pwconf"
cp /usr/share/pipewire/pipewire.conf "$HOME/pwconf/"
PIPEWIRE_CONFIG_DIR="$HOME/pwconf" pipewire >"$HOME/pw.log" 2>&1 & pw=$!
wireplumber >"$HOME/wp.log" 2>&1 & wp=$!
trap 'kill "$wp" "$pw" 2>/dev/null || true; wait || true' EXIT
sleep 1
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=Headset node.description=Headset media.class=Audio/Sink object.linger=true audio.position=[ FL FR ] }'
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=Mikro node.description=Mikro media.class=Audio/Source/Virtual object.linger=true audio.position=[ FL FR ] }'
sleep 1
if pw-link -i|grep -vE "^(Headset|Mikro|bluez_midi.server):"; then exit 1;fi
python3 - <<'PY'
import os,wave,math,struct
for hz in [331,713]:
 with wave.open(os.path.join(os.environ['HOME'],str(hz)+'.wav'),'wb') as w:
  w.setparams((1,2,16000,0,'NONE',''))
  w.writeframes(b''.join(struct.pack('<h',int(10000*(0.6+0.4*math.sin(i*0.002))*(i%16000<12000)*math.sin(2*math.pi*i*hz/16000))) for i in range(96000)))
PY
pw-play --target=0 -P '{ node.name="TestSystem" }' "$HOME/331.wav" &
pw-play --target=0 -P '{ node.name="TestMic" }' "$HOME/713.wav" &
sleep 0.4
pw-link TestSystem:output_MONO Headset:playback_FL
pw-link TestMic:output_MONO Mikro:input_FL
export TONFEDER_TEST_FREQUENZEN=1 TONFEDER_TEST_AUSGANG=Headset TONFEDER_TEST_MIKRO=""
"$bin" --ignored --nocapture
sleep 1
INNER
