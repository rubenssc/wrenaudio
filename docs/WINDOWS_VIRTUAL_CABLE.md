# Windows Virtual Audio Cable Setup Guide

To make your Android phone appear as a selectable **Microphone** and **Speaker** inside Windows (Discord, Zoom, OBS, browsers, games, etc.) without enabling Windows Kernel Test-Signing Mode, WrenAudio bridges audio through virtual audio cables.

## Option A: Simultaneous Microphone + Speaker (Recommended)

Install **two** virtual audio cable pairs (for example, **VB-Cable A + B** from VB-Audio):

1. **Cable A (Phone Microphone → Windows):**
   - In **WrenAudio Windows → Virtual Audio Devices**, select:
     - **Virtual Mic Render (Bridge writes to):** `CABLE-A Input (VB-Audio Cable A)`
     - **Virtual Mic Capture (Windows apps use):** `CABLE-A Output (VB-Audio Cable A)`
   - In Discord / Zoom / Windows Sound Settings, select **`CABLE-A Output`** as your **Microphone**.
2. **Cable B (Windows → Phone Speaker):**
   - In **WrenAudio Windows → Virtual Audio Devices**, select:
     - **Virtual Speaker Render (Windows apps play to):** `CABLE-B Input (VB-Audio Cable B)`
     - **Virtual Speaker Capture (Bridge reads from):** `CABLE-B Output (VB-Audio Cable B)`
   - In Windows Sound Settings, select **`CABLE-B Input`** as your **Speaker / Output Device**.

## Option B: Single Free VB-Cable (Microphone + Default-Output Speaker)

If you have only the free single **VB-Audio Virtual Cable** installed, leave the WrenAudio device settings on **Automatic**:
- The microphone uses the cable: WrenAudio writes to `CABLE Input`, and Windows apps select **`CABLE Output`** as their **Microphone**.
- The speaker captures your Windows **default playback device** via loopback and follows it when you plug in headphones or switch outputs, so it never competes with the microphone for the cable.

## Recommended Windows Sound Settings (Lowest Latency)

1. Press `Win + R`, run `mmsys.cpl`.
2. For each virtual cable endpoint (both Playback and Recording tabs) → **Properties → Advanced**:
   - Set Default Format to **16 bit, 48000 Hz (DVD Quality)** (or **24 bit, 48000 Hz**).
   - Matching **48,000 Hz** avoids OS resampling and minimizes end-to-end latency.
3. Optional: Rename `CABLE-A Output` to **WrenAudio Microphone** and `CABLE-B Input` to **WrenAudio Speaker** in `mmsys.cpl` for a native look across all Windows apps!
