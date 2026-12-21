<script lang="ts">
  import { studio } from "../lib/studio.svelte";
  import type { TrackedBox } from "../lib/types";

  let canvas: HTMLCanvasElement | undefined = $state();
  let boxW = $state(0);
  let boxH = $state(0);

  const out = $derived(studio.outputSize);
  const ratio = $derived(out.width / Math.max(1, out.height));
  /** The largest box of the output aspect that fits the available space. */
  const fit = $derived.by(() => {
    if (boxW <= 0 || boxH <= 0) return { w: 0, h: 0 };
    const h = Math.min(boxH, boxW / ratio);
    return { w: Math.floor(h * ratio), h: Math.floor(h) };
  });
  const showingLive = $derived(studio.running && studio.liveOutput !== null);
  const boxes: TrackedBox[] = $derived(studio.running ? (studio.live?.target?.boxes ?? []) : []);
  let hovered = $state<number | null>(null);

  /** The tracked person under a pointer position on the vertical output (source pixels). */
  function personAt(e: MouseEvent): TrackedBox | null {
    const viewport = studio.viewport;
    const target = e.currentTarget as HTMLElement | null;
    if (!viewport || !target) return null;
    const rect = target.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const x = viewport.x + ((e.clientX - rect.left) / rect.width) * viewport.w;
    const y = viewport.y + ((e.clientY - rect.top) / rect.height) * viewport.h;
    const hits = boxes.filter(
      (b) => x >= b.bbox.x1 && x <= b.bbox.x2 && y >= b.bbox.y1 && y <= b.bbox.y2,
    );
    const area = (b: TrackedBox) => (b.bbox.x2 - b.bbox.x1) * (b.bbox.y2 - b.bbox.y1);
    return hits.sort((a, b) => area(a) - area(b))[0] ?? null;
  }

  function onclick(e: MouseEvent): void {
    if (!studio.running) return;
    const hit = personAt(e);
    if (hit && e.shiftKey) void studio.lock({ type: "castAdd", id: hit.id });
    else if (hit) void studio.lock({ type: "lockTrack", id: hit.id });
    else if (studio.following) void studio.lock({ type: "auto" });
  }

  $effect(() => {
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const live = studio.running ? studio.liveOutput : null;
    try {
      if (live) {
        if (canvas.width !== live.width || canvas.height !== live.height) {
          canvas.width = live.width;
          canvas.height = live.height;
        }
        ctx.drawImage(live.bitmap, 0, 0);
        return;
      }
      // Not live: crop the still with the resting Green viewport.
      const image = studio.stageImage;
      const viewport = studio.viewport;
      const size = studio.frameSize;
      const width = 360;
      const height = Math.round(width / ratio);
      if (canvas.width !== width || canvas.height !== height) {
        canvas.width = width;
        canvas.height = height;
      }
      ctx.fillStyle = "#07080a";
      ctx.fillRect(0, 0, width, height);
      if (image && viewport && size.width > 0) {
        const sx = image.width / size.width;
        const sy = image.height / size.height;
        ctx.imageSmoothingQuality = "high";
        ctx.drawImage(
          image.bitmap,
          viewport.x * sx,
          viewport.y * sy,
          viewport.w * sx,
          viewport.h * sy,
          0,
          0,
          width,
          height,
        );
      }
    } catch {
      // The bitmap was replaced before it was drawn; the next frame redraws.
    }
  });
</script>

<div class="flex min-h-0 flex-1 flex-col items-center gap-2 p-3">
  <div class="flex w-full items-center justify-between">
    <span class="field-label">Output</span>
    <span class="flex items-center gap-1.5">
      {#if studio.upscale > 1.15}
        <span
          class="chip text-led-amber"
          title="The crop from the source is smaller than the output, so the picture is enlarged. Use a higher camera mode (or source), a taller Red Zone, or a smaller output resolution."
        >
          Upscaled {studio.upscale.toFixed(1)}×
        </span>
      {/if}
      <span class="chip">{out.width}×{out.height}</span>
    </span>
  </div>
  <div
    class="flex min-h-0 w-full flex-1 items-center justify-center"
    bind:clientWidth={boxW}
    bind:clientHeight={boxH}
  >
    <div
      class="relative overflow-hidden rounded-xl border-2 bg-black shadow-xl shadow-black/50"
      class:border-zone-red={studio.outputsActive}
      class:border-frame-green={!studio.outputsActive}
      style:width="{fit.w}px"
      style:height="{fit.h}px"
    >
      <!-- Pointer shortcut for the wide editor's click-to-follow; keyboard users pick people
         there. -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        class="h-full w-full"
        style:cursor={hovered !== null ? "pointer" : "default"}
        title={studio.running
          ? "Click a person to follow them, Shift-click to add them to the cast"
          : undefined}
        {onclick}
        onmousemove={(e) => (hovered = studio.running ? (personAt(e)?.id ?? null) : null)}
        onmouseleave={() => (hovered = null)}
      >
        <canvas bind:this={canvas} class="h-full w-full"></canvas>
      </div>
      <div class="absolute top-2 left-2 flex gap-1">
        {#if studio.outputsActive}
          <span class="badge badge-live"><span class="led bg-white"></span> Live</span>
        {:else if showingLive}
          <span class="badge badge-muted">Preview</span>
        {:else if studio.stageImage}
          <span class="badge badge-muted">Framing</span>
        {/if}
        {#if studio.following}
          <span class="badge badge-muted" title="Click empty space to go back to automatic">
            Following
          </span>
        {/if}
        {#if studio.liveInfo.recording}
          <span class="badge badge-live">Rec</span>
        {/if}
      </div>
      {#if !studio.stageImage && !showingLive}
        <p
          class="absolute inset-0 flex items-center justify-center p-4 text-center text-xs text-studio-500"
        >
          The reframed shot appears here.
        </p>
      {/if}
    </div>
  </div>
</div>
