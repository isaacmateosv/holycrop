<script lang="ts">
  import { defaultSink, OUTPUT_LABELS, obsReadable, sinkKind } from "../lib/api";
  import { formatEta, percent } from "../lib/format";
  import { studio } from "../lib/studio.svelte";
  import type { OutputKind, SinkConfig } from "../lib/types";
  import Icon from "./Icon.svelte";

  /** Output kinds offered as one-tap toggles (the Pro inspector configures the rest). */
  const QUICK: OutputKind[] = [
    "syphon",
    "spout2",
    "v4l2loopback",
    "srt",
    "shared-memory",
    "virtual-camera",
  ];

  const OUTPUT_HINTS: Partial<Record<OutputKind, string>> = {
    syphon: "OBS and other Mac video apps",
    spout2: "OBS and other Windows video apps",
    v4l2loopback: "Linux virtual webcam device",
    srt: "Low-latency stream on this computer",
    "shared-memory": "Fastest path into OBS (needs the plugin)",
    "virtual-camera": "Shows up as a webcam in Zoom, Meet…",
  };

  const supported = $derived(
    QUICK.filter((kind) => studio.status?.outputs.find((o) => o.kind === kind)?.supported ?? false),
  );
  const enabled: OutputKind[] = $derived(studio.settings.outputs.map(sinkKind));
  const canObs = $derived(studio.settings.outputs.some(obsReadable));
  const exportUi = $derived(studio.exportUi);

  function toggle(kind: OutputKind): void {
    const outputs: SinkConfig[] = enabled.includes(kind)
      ? studio.settings.outputs.filter((o) => sinkKind(o) !== kind)
      : [...studio.settings.outputs, defaultSink(kind)];
    void studio.setOutputsConfig(outputs);
  }
</script>

<div class="space-y-3 border-t border-studio-700 p-3">
  {#if studio.tab !== "batch"}
    <!-- Live -->
    <div class="space-y-2">
      {#if !studio.running}
        <button
          type="button"
          class="btn btn-lg btn-go w-full"
          disabled={!studio.sourceSpec || studio.starting}
          onclick={() => studio.startPreview()}
        >
          <Icon name="play" />
          {studio.starting ? "Starting…" : "Start Preview"}
        </button>
      {:else if !studio.outputsActive}
        <button
          type="button"
          class="btn btn-lg btn-live w-full"
          disabled={studio.starting}
          onclick={() => studio.goLive()}
        >
          <Icon name="broadcast" /> Start Live Output (OBS)
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-lg w-full border-zone-red text-zone-red"
          disabled={studio.starting}
          onclick={() => studio.stopOutput()}
        >
          <Icon name="stop" /> Stop Live Output
        </button>
      {/if}

      {#if studio.running}
        <button
          type="button"
          class="btn btn-ghost w-full text-xs"
          disabled={studio.starting}
          onclick={() => studio.stopPreview()}
        >
          <Icon name="stop" size={13} /> Stop Preview
        </button>
      {/if}

      <section class="space-y-1 pt-1" aria-labelledby="send-to">
        <h3 id="send-to" class="field-label">Send to</h3>
        {#each supported as kind (kind)}
          <label class="out-row">
            <span class="min-w-0">
              <span class="block truncate text-xs text-studio-100">{OUTPUT_LABELS[kind]}</span>
              <span class="hint block truncate">{OUTPUT_HINTS[kind]}</span>
            </span>
            <input
              type="checkbox"
              role="switch"
              class="toggle"
              checked={enabled.includes(kind)}
              onchange={() => toggle(kind)}
            />
          </label>
        {/each}
      </section>

      <button
        type="button"
        class="btn w-full"
        disabled={!canObs}
        title={canObs
          ? "Adds the Holy Crop source to the current OBS scene"
          : "Enable an output OBS can read first"}
        onclick={() => studio.connectObs()}
      >
        <Icon name="monitor" /> Connect to OBS
      </button>
      {#if studio.obsNeedsPassword}
        <form
          class="flex gap-1.5"
          onsubmit={(e) => {
            e.preventDefault();
            void studio.connectObs();
          }}
        >
          <input
            class="input"
            type="password"
            placeholder="OBS WebSocket password"
            autocomplete="off"
            bind:value={studio.obsPassword}
          />
          <button type="submit" class="btn">Connect</button>
        </form>
        <p class="hint">OBS → Tools → WebSocket Server Settings. Kept in memory only.</p>
      {/if}

      <section class="space-y-1 border-t border-studio-700 pt-2" aria-labelledby="record-label">
        <h3 id="record-label" class="field-label">Recording</h3>
        <label class="out-row">
          <span class="flex min-w-0 items-center gap-2">
            <span class="rec-dot" class:rec-on={studio.record}></span>
            <span class="min-w-0">
              <span class="block text-xs text-studio-100">Record to MP4</span>
              <span class="hint block truncate">Saves the vertical output while live</span>
            </span>
          </span>
          <input
            type="checkbox"
            role="switch"
            class="toggle"
            checked={studio.record}
            onchange={(e) => (studio.record = e.currentTarget.checked)}
          />
        </label>
      </section>
    </div>
  {/if}

  {#if studio.exportInput || exportUi}
    <!-- Export -->
    <div class="space-y-2 border-t border-studio-700 pt-3">
      {#if studio.exporting && exportUi}
        <div class="space-y-1.5">
          <div class="flex justify-between text-xs">
            <span class="text-studio-200">
              {exportUi.stage === "download" ? "Downloading clip…" : "Exporting…"}
            </span>
            <span class="font-mono text-studio-300">
              {percent(exportUi.percent)}
              {#if exportUi.etaSec}· {formatEta(exportUi.etaSec)}{/if}
            </span>
          </div>
          <div class="progress"><div style:width="{exportUi.percent ?? 2}%"></div></div>
          <button
            type="button"
            class="btn btn-ghost w-full text-xs"
            onclick={() => studio.cancelExport()}
          >
            Cancel export
          </button>
        </div>
      {:else}
        <button
          type="button"
          class="btn btn-lg btn-primary w-full"
          disabled={!studio.exportInput}
          onclick={() => studio.exportVideo()}
        >
          <Icon name="download" /> Export Vertical Video
        </button>
        {#if exportUi?.stage === "failed"}
          <p class="text-xs text-zone-red">{exportUi.error}</p>
        {/if}
      {/if}
      <button
        type="button"
        class="btn w-full"
        disabled={!studio.exportInput}
        onclick={() => studio.addToQueue()}
      >
        <Icon name="plus" /> Add {studio.clipRange ? "Clip" : "Video"} to Batch Queue
      </button>
    </div>
  {/if}
</div>

<style>
  .out-row {
    display: flex;
    cursor: pointer;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    border-radius: 0.375rem;
    padding: 0.25rem 0.375rem;
    margin-inline: -0.375rem;
  }

  .out-row:hover {
    background-color: var(--color-studio-800);
  }

  .rec-dot {
    width: 0.625rem;
    height: 0.625rem;
    flex-shrink: 0;
    border-radius: 999px;
    border: 1.5px solid var(--color-studio-400);
  }

  .rec-on {
    border-color: var(--color-zone-red);
    background-color: var(--color-zone-red);
  }
</style>
