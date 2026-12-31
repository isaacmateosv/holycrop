<script lang="ts">
  import { ASPECTS, MIN_ZONE_FRACTION, fixedResolution, sanitizeZone } from "../lib/geometry";
  import { studio, type EditorTool } from "../lib/studio.svelte";
  import type { CaptureStatus, NormRect, TrackedBox, ZonePreset } from "../lib/types";
  import Icon, { type IconName } from "./Icon.svelte";
  import CastBar from "./CastBar.svelte";
  import TelemetryHud from "./TelemetryHud.svelte";

  const ZONE_PRESETS: { id: ZonePreset; label: string }[] = [
    { id: "fullFrame", label: "Full Frame" },
    { id: "stageCrop", label: "Stage Crop" },
    { id: "closeUp", label: "Close-Up" },
  ];

  const TOOLS: { id: EditorTool; label: string; short: string; icon: IconName; hint: string }[] = [
    {
      id: "zone",
      label: "Adjust Zone",
      short: "Zone",
      icon: "move",
      hint: "Click a person to follow them; Shift-click to add them to the cast (keys 1–6 switch). Drag the red box to move or resize the zone; Alt-drag draws a new one.",
    },
    {
      id: "color",
      label: "Pick Outfit Color",
      short: "Outfit",
      icon: "pipette",
      hint: "Click the subject's clothing: Holy Crop follows that colour, even after they leave and come back.",
    },
    {
      id: "home",
      label: "Set Home Anchor",
      short: "Home",
      icon: "home",
      hint: "Click where the frame should rest when nobody is visible (e.g. the podium).",
    },
  ];

  const HANDLES = ["nw", "n", "ne", "e", "se", "s", "sw", "w"] as const;
  type Handle = (typeof HANDLES)[number];
  const CURSORS: Record<Handle, string> = {
    nw: "nwse-resize",
    se: "nwse-resize",
    ne: "nesw-resize",
    sw: "nesw-resize",
    n: "ns-resize",
    s: "ns-resize",
    e: "ew-resize",
    w: "ew-resize",
  };

  let canvas: HTMLCanvasElement | undefined = $state();
  let svg: SVGSVGElement | undefined = $state();
  let boxW = $state(0);
  let boxH = $state(0);

  const W = $derived(studio.frameSize.width);
  const H = $derived(studio.frameSize.height);
  const zone = $derived(studio.profile.redZone);
  const red = $derived({ x: zone.x * W, y: zone.y * H, w: zone.w * W, h: zone.h * H });
  const viewport = $derived(studio.viewport);
  const boxes: TrackedBox[] = $derived(studio.running ? (studio.live?.target?.boxes ?? []) : []);
  const home = $derived(studio.profile.subject.fallback.home);
  /** Source pixels per screen pixel (keeps handles a constant on-screen size). */
  const unit = $derived(boxW > 24 && boxH > 24 ? Math.max(W / (boxW - 24), H / (boxH - 24)) : 1);
  const activeTool = $derived(TOOLS.find((t) => t.id === studio.tool) ?? TOOLS[0]);
  const colorLock = $derived(studio.profile.subject.colorLock);
  const notice = $derived(studio.running ? (studio.live?.target?.notice ?? null) : null);
  const capture = $derived(studio.running ? (studio.live?.capture ?? null) : null);
  const out = $derived(studio.outputSize);
  const fixed = $derived(fixedResolution(studio.profile));
  /** Free form: the output is the Red Zone itself (the green frame matches it exactly). */
  const freeForm = $derived(!fixed && studio.profile.aspect === "free");
  const castLabel = (slot: number) => studio.cast[slot - 1]?.label ?? "";

  // Draw the newest frame (live preview or still) into the canvas.
  $effect(() => {
    const image = studio.stageImage;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    if (!image) {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      return;
    }
    if (canvas.width !== image.width || canvas.height !== image.height) {
      canvas.width = image.width;
      canvas.height = image.height;
    }
    try {
      ctx.drawImage(image.bitmap, 0, 0);
    } catch {
      // The bitmap was replaced (and closed) before this frame was drawn.
    }
  });

  // ---------------------------------------------------------------------------------------
  // Pointer interaction (all maths in normalized coordinates)

  type Drag =
    | { kind: "move"; start: Pt; zone: NormRect; pick: number | null }
    | { kind: "resize"; handle: Handle; start: Pt; zone: NormRect }
    | { kind: "draw"; start: Pt; pick: number | null }
    | { kind: "click"; start: Pt };
  type Pt = { x: number; y: number };

  let drag: Drag | null = null;
  let moved = false;
  /** Track id under the pointer (click-to-follow target). */
  let hovered = $state<number | null>(null);

  /** The tracked person under a normalized point, smallest box first (people overlap). */
  function personAt(p: Pt): TrackedBox | null {
    const x = p.x * W;
    const y = p.y * H;
    const hits = boxes.filter(
      (b) => x >= b.bbox.x1 && x <= b.bbox.x2 && y >= b.bbox.y1 && y <= b.bbox.y2,
    );
    const area = (b: TrackedBox) => (b.bbox.x2 - b.bbox.x1) * (b.bbox.y2 - b.bbox.y1);
    return hits.sort((a, b) => area(a) - area(b))[0] ?? null;
  }

  const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
  const round4 = (v: number) => Math.round(v * 10000) / 10000;

  function toNorm(e: PointerEvent): Pt | null {
    const ctm = svg?.getScreenCTM();
    if (!ctm || W <= 0 || H <= 0) return null;
    const p = new DOMPoint(e.clientX, e.clientY).matrixTransform(ctm.inverse());
    return { x: clamp01(p.x / W), y: clamp01(p.y / H) };
  }

  function inside(z: NormRect, p: Pt): boolean {
    return p.x >= z.x && p.x <= z.x + z.w && p.y >= z.y && p.y <= z.y + z.h;
  }

  function commit(next: NormRect): void {
    const z = sanitizeZone(next);
    studio.updateProfile((p) => {
      p.redZone = { x: round4(z.x), y: round4(z.y), w: round4(z.w), h: round4(z.h) };
    });
  }

  function resize(z: NormRect, handle: Handle, dx: number, dy: number): NormRect {
    let left = z.x;
    let top = z.y;
    let right = z.x + z.w;
    let bottom = z.y + z.h;
    const min = MIN_ZONE_FRACTION;
    if (handle.includes("w")) left = Math.min(right - min, Math.max(0, left + dx));
    if (handle.includes("e")) right = Math.max(left + min, Math.min(1, right + dx));
    if (handle.includes("n")) top = Math.min(bottom - min, Math.max(0, top + dy));
    if (handle.includes("s")) bottom = Math.max(top + min, Math.min(1, bottom + dy));
    return { x: left, y: top, w: right - left, h: bottom - top };
  }

  function onpointerdown(e: PointerEvent): void {
    if (e.button !== 0) return;
    const p = toNorm(e);
    if (!p || !svg) return;
    svg.setPointerCapture(e.pointerId);
    moved = false;
    const handle = (e.target as Element).getAttribute("data-handle") as Handle | null;
    if (studio.tool !== "zone") drag = { kind: "click", start: p };
    else if (handle) drag = { kind: "resize", handle, start: p, zone: { ...zone } };
    // Alt-drag always draws a new zone, and so does any drag when the zone fills the picture
    // (there is no outside left to start one from).
    else if (e.altKey || !inside(zone, p) || (zone.w >= 0.999 && zone.h >= 0.999))
      drag = { kind: "draw", start: p, pick: personAt(p)?.id ?? null };
    else drag = { kind: "move", start: p, zone: { ...zone }, pick: personAt(p)?.id ?? null };
  }

  function onpointermove(e: PointerEvent): void {
    const p = toNorm(e);
    if (!p) return;
    if (!drag) {
      hovered = studio.tool === "zone" ? (personAt(p)?.id ?? null) : null;
      return;
    }
    const dx = p.x - drag.start.x;
    const dy = p.y - drag.start.y;
    if (!moved && Math.hypot(dx * boxW, dy * boxH) < 3) return;
    moved = true;
    switch (drag.kind) {
      case "move":
        commit({
          ...drag.zone,
          x: Math.min(1 - drag.zone.w, Math.max(0, drag.zone.x + dx)),
          y: Math.min(1 - drag.zone.h, Math.max(0, drag.zone.y + dy)),
        });
        break;
      case "resize":
        commit(resize(drag.zone, drag.handle, dx, dy));
        break;
      case "draw": {
        const w = Math.abs(dx);
        const h = Math.abs(dy);
        if (w >= MIN_ZONE_FRACTION && h >= MIN_ZONE_FRACTION) {
          commit({ x: Math.min(p.x, drag.start.x), y: Math.min(p.y, drag.start.y), w, h });
        }
        break;
      }
      case "click":
        break;
    }
  }

  function onpointerup(e: PointerEvent): void {
    const current = drag;
    drag = null;
    if (svg?.hasPointerCapture(e.pointerId)) svg.releasePointerCapture(e.pointerId);
    if (!current || moved) return;
    if (
      (current.kind === "move" || current.kind === "draw") &&
      studio.running &&
      inside(zone, current.start)
    ) {
      // A click (no drag) inside the zone, even one that fills the picture: follow the person
      // under it, or go back to automatic when the click lands on nobody.
      if (current.pick !== null && e.shiftKey)
        void studio.lock({ type: "castAdd", id: current.pick });
      else if (current.pick !== null) void studio.lock({ type: "lockTrack", id: current.pick });
      else if (studio.following) void studio.lock({ type: "auto" });
      return;
    }
    if (current.kind !== "click") return;
    const point = current.start;
    switch (studio.tool) {
      case "color":
        void studio.lock({ type: "pickColorAt", point });
        break;
      case "home":
        void studio.lock({ type: "setHome", point });
        break;
      case "zone":
        break;
    }
  }

  function onkeydown(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      if (studio.tool !== "zone") studio.tool = "zone";
      else if (studio.following) void studio.lock({ type: "auto" });
      return;
    }
    const step = e.shiftKey ? 0.05 : 0.01;
    const delta: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const d = delta[e.key];
    if (!d) return;
    e.preventDefault();
    if (e.altKey) commit({ ...zone, w: zone.w + d[0], h: zone.h + d[1] });
    else commit({ ...zone, x: zone.x + d[0], y: zone.y + d[1] });
  }

  function handlePoint(h: Handle): Pt {
    const x = h.includes("w") ? red.x : h.includes("e") ? red.x + red.w : red.x + red.w / 2;
    const y = h.includes("n") ? red.y : h.includes("s") ? red.y + red.h : red.y + red.h / 2;
    return { x, y };
  }

  function captureMessage(status: CaptureStatus | null): string | null {
    switch (status?.state) {
      case "connecting":
        return "Connecting to the source…";
      case "warmingUp":
        return "Waiting for the first real frame…";
      case "reconnecting":
        return `Source lost — reconnecting (attempt ${status.attempt})… ${(status.reason.split("\n")[0] ?? "").slice(0, 160)}`;
      case "ended":
        return "The source ended.";
      case "failed":
        return `Source failed: ${status.reason}`;
      default:
        return null;
    }
  }

  function hsvCss(hue: number, sat: number, val: number): string {
    // HSV → HSL for CSS.
    const l = val * (1 - sat / 2);
    const s = l === 0 || l === 1 ? 0 : (val - l) / Math.min(l, 1 - l);
    return `hsl(${hue.toFixed(0)} ${(s * 100).toFixed(0)}% ${(l * 100).toFixed(0)}%)`;
  }

  const emptyMessage = $derived.by(() => {
    if (studio.stageImage) return null;
    if (studio.stillLoading || studio.probing) return "Loading a frame…";
    if (studio.starting) return "Starting the preview…";
    switch (studio.tab) {
      case "camera":
        return "Choose a camera, then press Start Preview to see it here.";
      case "online":
        return studio.isLiveSource
          ? "Press Start Preview to watch the stream and set up the Red Zone."
          : "Paste a link on the left to load a frame.";
      case "file":
        return "Open or drop a video file to load a frame.";
      case "batch":
        return "Queued videos use this Red Zone and the current settings.";
    }
  });
</script>

<div class="flex min-h-0 flex-1 flex-col">
  <!-- Toolbar -->
  <div class="flex flex-wrap items-center gap-2 border-b border-studio-700 bg-studio-850 px-3 py-2">
    <div class="seg" role="group" aria-label="Red Zone presets">
      {#each ZONE_PRESETS as preset (preset.id)}
        <button type="button" onclick={() => studio.applyZonePreset(preset.id)}>
          {preset.label}
        </button>
      {/each}
    </div>
    <div class="seg" role="group" aria-label="Output aspect ratio">
      {#each ASPECTS as aspect (aspect.id)}
        <button
          type="button"
          title={aspect.hint}
          aria-pressed={!fixed && studio.profile.aspect === aspect.id}
          onclick={() =>
            studio.updateProfile((p) => {
              p.aspect = aspect.id;
              p.output.resolution = null;
            })}
        >
          {aspect.label}
        </button>
      {/each}
    </div>
    {#if fixed}
      <span
        class="chip"
        title="Fixed output resolution (Pro → Encoding); pick an aspect to go back to automatic sizing"
      >
        Fixed {fixed.width}×{fixed.height}
      </span>
    {/if}

    <div class="ml-auto flex items-center gap-1">
      {#if colorLock}
        <span class="chip flex items-center gap-1.5" title="Outfit colour lock">
          <span
            class="inline-block size-3 rounded-sm border border-black/40"
            style="background: {hsvCss(
              colorLock.range.hue,
              (colorLock.range.satMin + colorLock.range.satMax) / 2,
              (colorLock.range.valMin + colorLock.range.valMax) / 2,
            )}"
          ></span>
          Outfit
          <button
            type="button"
            class="text-studio-400 hover:text-studio-100"
            aria-label="Clear outfit lock"
            onclick={() => studio.lock({ type: "auto" })}
          >
            <Icon name="close" size={11} />
          </button>
        </span>
      {/if}
      {#if home}
        <span class="chip flex items-center gap-1" title="Home anchor">
          <Icon name="home" size={11} />
          <button
            type="button"
            class="text-studio-400 hover:text-studio-100"
            aria-label="Clear home anchor"
            onclick={() => studio.lock({ type: "setHome", point: null })}
          >
            <Icon name="close" size={11} />
          </button>
        </span>
      {/if}
    </div>
  </div>

  <div class="flex min-h-0 flex-1">
    <div
      class="flex w-[4.25rem] shrink-0 flex-col gap-1 border-r border-studio-700 bg-studio-850 p-1.5"
      role="toolbar"
      aria-label="Editor tools"
      aria-orientation="vertical"
    >
      {#each TOOLS as tool (tool.id)}
        <button
          type="button"
          class="rail-btn"
          class:rail-active={studio.tool === tool.id}
          title="{tool.label}: {tool.hint}"
          aria-label={tool.label}
          aria-pressed={studio.tool === tool.id}
          onclick={() => (studio.tool = studio.tool === tool.id ? "zone" : tool.id)}
        >
          <Icon name={tool.icon} size={18} />
          <span>{tool.short}</span>
        </button>
      {/each}
      <div class="my-1 h-px bg-studio-700"></div>
      <button
        type="button"
        class="rail-btn"
        title="Auto-Follow: follow the main person automatically (releases locks)"
        aria-label="Auto-Follow"
        onclick={() => studio.lock({ type: "auto" })}
      >
        <Icon name="auto" size={18} />
        <span>Auto</span>
      </button>
      <button
        type="button"
        class="rail-btn"
        title="Reset to Center: release the lock and glide back to the Red Zone centre"
        aria-label="Reset to Center"
        onclick={() => studio.lock({ type: "recenter" })}
      >
        <Icon name="reset" size={18} />
        <span>Center</span>
      </button>
    </div>

    <!-- Canvas -->
    <div
      class="relative min-h-0 flex-1 bg-studio-950"
      style="background-image: radial-gradient(var(--color-studio-800) 1px, transparent 1px); background-size: 18px 18px;"
      bind:clientWidth={boxW}
      bind:clientHeight={boxH}
    >
      <canvas
        bind:this={canvas}
        class="absolute top-3 left-3 h-[calc(100%-1.5rem)] w-[calc(100%-1.5rem)] object-contain"
        class:invisible={!studio.stageImage}
      ></canvas>

      <!-- The editor is a custom pointer/keyboard surface: WAI-ARIA's `application` role is the
         right one, but Svelte classifies it as non-interactive. -->
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <svg
        bind:this={svg}
        class="absolute top-3 left-3 h-[calc(100%-1.5rem)] w-[calc(100%-1.5rem)] touch-none outline-none select-none"
        viewBox="0 0 {W} {H}"
        preserveAspectRatio="xMidYMid meet"
        overflow="visible"
        role="application"
        aria-label="Red Zone editor. Arrow keys move the zone, Alt with arrows resizes it, Shift moves faster."
        tabindex="0"
        style:cursor={studio.tool !== "zone" ? "cell" : hovered !== null ? "pointer" : "crosshair"}
        {onpointerdown}
        {onpointermove}
        {onpointerup}
        onpointercancel={onpointerup}
        onpointerleave={() => (hovered = null)}
        {onkeydown}
      >
        <rect x="0" y="0" width={W} height={H} fill="transparent" />
        {#if !studio.stageImage}
          <rect
            x="0"
            y="0"
            width={W}
            height={H}
            fill="none"
            stroke="var(--color-studio-600)"
            stroke-dasharray="6 6"
            vector-effect="non-scaling-stroke"
            pointer-events="none"
          />
        {/if}

        <!-- Dim everything outside the Red Zone -->
        <path
          d="M0 0H{W}V{H}H0Z M{red.x} {red.y}h{red.w}v{red.h}h{-red.w}Z"
          fill-rule="evenodd"
          fill="rgb(0 0 0 / 0.5)"
          pointer-events="none"
        />

        <!-- Tracked people -->
        {#each boxes as box (box.id)}
          <g pointer-events="none">
            <rect
              x={box.bbox.x1}
              y={box.bbox.y1}
              width={box.bbox.x2 - box.bbox.x1}
              height={box.bbox.y2 - box.bbox.y1}
              fill={box.id === hovered && !box.isTarget ? "rgb(255 255 255 / 0.08)" : "none"}
              stroke={box.isTarget
                ? "var(--color-frame-green)"
                : box.id === hovered
                  ? "white"
                  : "rgb(255 255 255 / 0.55)"}
              stroke-width={box.isTarget || box.id === hovered ? 2 : 1}
              stroke-dasharray={box.isTarget || box.id === hovered ? "" : "4 3"}
              vector-effect="non-scaling-stroke"
            />
            <text
              x={Math.max(box.bbox.x1, 0) + 4 * unit}
              y={Math.max(box.bbox.y1, 0) + 13 * unit}
              font-size={11 * unit}
              font-family="ui-sans-serif, system-ui, sans-serif"
              font-weight={box.isTarget || box.id === hovered ? 600 : 400}
              fill={box.isTarget ? "var(--color-frame-green)" : "white"}
            >
              {#if box.castSlot !== null}
                {box.castSlot} · {castLabel(box.castSlot)}{box.isTarget ? " · following" : ""}
              {:else if box.isTarget && studio.following}
                Following · Esc for auto
              {:else if box.id === hovered && !box.isTarget}
                Click to follow · Shift-click to add to cast
              {:else if box.isTarget}
                Auto
              {/if}
            </text>
          </g>
        {/each}

        <!-- Green viewport -->
        {#if viewport}
          <rect
            x={viewport.x}
            y={viewport.y}
            width={viewport.w}
            height={viewport.h}
            fill="rgb(34 229 132 / 0.06)"
            stroke={freeForm ? "none" : "var(--color-frame-green)"}
            stroke-width="2"
            vector-effect="non-scaling-stroke"
            pointer-events="none"
          />
        {/if}

        <!-- Red Zone (drag to move) -->
        <rect
          x={red.x}
          y={red.y}
          width={red.w}
          height={red.h}
          fill="transparent"
          stroke="var(--color-zone-red)"
          stroke-width="2"
          vector-effect="non-scaling-stroke"
          style:cursor={studio.tool === "zone" ? "move" : "cell"}
        />
        <text
          x={red.x + 6 * unit}
          y={red.y - 6 * unit > 12 * unit ? red.y - 6 * unit : red.y + 16 * unit}
          font-size={11 * unit}
          font-weight="700"
          fill="var(--color-zone-red)"
          pointer-events="none"
        >
          RED ZONE
        </text>

        {#if studio.tool === "zone"}
          {#each HANDLES as handle (handle)}
            {@const p = handlePoint(handle)}
            <rect
              data-handle={handle}
              x={p.x - 5 * unit}
              y={p.y - 5 * unit}
              width={10 * unit}
              height={10 * unit}
              rx={2 * unit}
              fill="var(--color-studio-950)"
              stroke="var(--color-zone-red)"
              stroke-width="2"
              vector-effect="non-scaling-stroke"
              style:cursor={CURSORS[handle]}
            />
          {/each}
        {/if}

        <!-- Home anchor -->
        {#if home}
          <g pointer-events="none" transform="translate({home.x * W} {home.y * H})">
            <circle
              r={9 * unit}
              fill="rgb(61 155 255 / 0.25)"
              stroke="var(--color-led-blue)"
              stroke-width="2"
              vector-effect="non-scaling-stroke"
            />
            <circle r={2 * unit} fill="var(--color-led-blue)" />
          </g>
        {/if}
      </svg>

      {#if emptyMessage}
        <div class="pointer-events-none absolute inset-0 flex items-center justify-center p-8">
          <p
            class="max-w-sm rounded-lg bg-studio-900/85 px-4 py-3 text-center text-sm text-studio-300"
          >
            {emptyMessage}
          </p>
        </div>
      {/if}

      {#if captureMessage(capture)}
        <div class="pointer-events-none absolute inset-x-0 top-3 flex justify-center">
          <p
            class="flex items-center gap-2 rounded-full bg-studio-900/90 px-4 py-1.5 text-xs text-studio-200"
          >
            <span class="led led-amber led-blink"></span>{captureMessage(capture)}
          </p>
        </div>
      {/if}

      {#if notice}
        <div class="pointer-events-none absolute inset-x-0 bottom-3 flex justify-center">
          <p class="rounded-full bg-studio-900/90 px-4 py-1.5 text-xs text-led-amber">{notice}</p>
        </div>
      {/if}

      {#if studio.mode === "pro" && studio.running}
        <TelemetryHud />
      {/if}
    </div>
  </div>

  <CastBar />

  <!-- Hint / geometry line -->
  <div
    class="flex h-8 shrink-0 items-center gap-3 border-t border-studio-700 bg-studio-850 px-3 font-mono text-[11px] text-studio-400"
  >
    <Icon name={activeTool?.icon ?? "move"} size={13} />
    <span class="truncate font-sans">
      {freeForm && studio.tool === "zone"
        ? "Free form: the output is the Red Zone. Drag its edges and corners to shape it, drag inside to move it, Alt-drag to draw a new one."
        : activeTool?.hint}
    </span>
    {#if studio.mode === "pro"}
      <span class="ml-auto shrink-0 tabular-nums">
        zone {zone.x.toFixed(3)}, {zone.y.toFixed(3)} · {zone.w.toFixed(3)}×{zone.h.toFixed(3)}
        {#if studio.geometry}
          · crop {studio.geometry.crop.width}×{studio.geometry.crop.height}
        {/if}
        · out {out.width}×{out.height}
      </span>
    {/if}
  </div>
</div>

<style>
  .rail-btn {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.2rem;
    border: 1px solid transparent;
    border-radius: 0.5rem;
    padding: 0.45rem 0.15rem;
    font-size: 0.625rem;
    font-weight: 600;
    color: var(--color-studio-300);
  }

  .rail-btn:hover:not(:disabled) {
    background-color: var(--color-studio-700);
    color: var(--color-studio-100);
  }

  .rail-btn:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }

  .rail-btn:focus-visible {
    outline: 2px solid var(--color-led-blue);
    outline-offset: 1px;
  }

  .rail-active {
    border-color: var(--color-frame-green);
    background-color: rgb(34 229 132 / 0.08);
    color: var(--color-frame-green);
  }
</style>
