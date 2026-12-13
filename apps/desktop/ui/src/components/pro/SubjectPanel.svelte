<script lang="ts">
  import { studio } from "../../lib/studio.svelte";
  import type { AutoStrategy, FallbackAction, HsvRange, SwitchPolicy } from "../../lib/types";
  import Select from "../ui/Select.svelte";
  import Slider from "../ui/Slider.svelte";
  import Toggle from "../ui/Toggle.svelte";

  const s = $derived(studio.profile.subject);
  const c = $derived(s.cast);

  const POLICIES: { value: SwitchPolicy; label: string }[] = [
    { value: "director", label: "Manual: number keys and clicks only" },
    { value: "priority", label: "Priority: member 1 when on stage, else the next" },
    { value: "activity", label: "Activity: whoever is clearly most active" },
  ];
  const lock = $derived(s.colorLock);

  const STRATEGIES: { value: AutoStrategy; label: string }[] = [
    { value: "balanced", label: "Balanced (size, confidence, centre)" },
    { value: "largest", label: "Largest person" },
    { value: "highestConfidence", label: "Most confident detection" },
    { value: "closestToCenter", label: "Closest to the zone centre" },
  ];

  const FALLBACKS: { value: FallbackAction; label: string }[] = [
    { value: "holdPosition", label: "Stay where it is" },
    { value: "returnToCenter", label: "Return to the zone centre" },
    { value: "switchToNextSubject", label: "Switch to the next person" },
    { value: "homeAnchor", label: "Go to the home anchor" },
  ];

  function setRange(key: keyof HsvRange, value: number): void {
    studio.updateProfile((p) => {
      if (p.subject.colorLock) p.subject.colorLock.range[key] = value;
    });
  }
</script>

<Select
  label="Automatic subject choice"
  value={s.autoStrategy}
  options={STRATEGIES}
  onchange={(v) => studio.updateProfile((p) => (p.subject.autoStrategy = v))}
/>

<h4 class="field-label pt-2">Outfit colour lock</h4>
{#if lock}
  <Slider
    label="Hue"
    value={lock.range.hue}
    min={0}
    max={359}
    step={1}
    digits={0}
    unit="°"
    onchange={(v) => setRange("hue", v)}
  />
  <Slider
    label="Hue tolerance"
    value={lock.range.hueTolerance}
    min={2}
    max={90}
    step={1}
    digits={0}
    unit="°"
    onchange={(v) => setRange("hueTolerance", v)}
  />
  <div class="grid grid-cols-2 gap-3">
    <Slider
      label="Saturation min"
      value={lock.range.satMin}
      min={0}
      max={1}
      onchange={(v) => setRange("satMin", v)}
    />
    <Slider
      label="Saturation max"
      value={lock.range.satMax}
      min={0}
      max={1}
      onchange={(v) => setRange("satMax", v)}
    />
    <Slider
      label="Brightness min"
      value={lock.range.valMin}
      min={0}
      max={1}
      onchange={(v) => setRange("valMin", v)}
    />
    <Slider
      label="Brightness max"
      value={lock.range.valMax}
      min={0}
      max={1}
      onchange={(v) => setRange("valMax", v)}
    />
  </div>
  <Slider
    label="Minimum colour coverage"
    value={lock.minRatio}
    min={0.02}
    max={0.8}
    scale={100}
    digits={0}
    unit="%"
    hint="Share of the torso that must match the colour"
    onchange={(v) =>
      studio.updateProfile((p) => {
        if (p.subject.colorLock) p.subject.colorLock.minRatio = v;
      })}
  />
  <button type="button" class="btn w-full text-xs" onclick={() => studio.lock({ type: "auto" })}>
    Clear the outfit lock
  </button>
{:else}
  <p class="hint">Use “Pick Outfit Color” on the canvas and click the subject's clothing.</p>
{/if}

<h4 class="field-label pt-2">Re-identification</h4>
<Slider
  label="Remember a lost subject for"
  value={s.reidWindowMs}
  min={0}
  max={15000}
  step={250}
  scale={0.001}
  digits={1}
  unit=" s"
  onchange={(v) => studio.updateProfile((p) => (p.subject.reidWindowMs = v))}
/>
<Slider
  label="Re-ID similarity"
  value={s.reidMinSimilarity}
  min={0.3}
  max={0.95}
  onchange={(v) => studio.updateProfile((p) => (p.subject.reidMinSimilarity = v))}
/>
<Slider
  label="Switch margin"
  value={s.switchMargin}
  min={1}
  max={3}
  step={0.05}
  digits={2}
  unit="×"
  hint="How much better another person must score before the frame switches"
  onchange={(v) => studio.updateProfile((p) => (p.subject.switchMargin = v))}
/>
<Slider
  label="Switch delay"
  value={s.switchDwellMs}
  min={0}
  max={3000}
  step={50}
  scale={0.001}
  digits={2}
  unit=" s"
  onchange={(v) => studio.updateProfile((p) => (p.subject.switchDwellMs = v))}
/>

<h4 class="field-label pt-2">When the subject is lost</h4>
<Slider
  label="Hold the shot for"
  value={s.fallback.holdMs}
  min={0}
  max={10000}
  step={100}
  scale={0.001}
  digits={1}
  unit=" s"
  onchange={(v) => studio.updateProfile((p) => (p.subject.fallback.holdMs = v))}
/>
<Select
  label="Then"
  value={s.fallback.action}
  options={FALLBACKS}
  onchange={(v) => studio.updateProfile((p) => (p.subject.fallback.action = v))}
/>
{#if s.fallback.action === "homeAnchor" && !s.fallback.home}
  <p class="hint text-led-amber">Set the home anchor with the home tool on the canvas.</p>
{/if}

<h4 class="field-label pt-2">Cast switching</h4>
<Select
  label="Switch between cast members"
  value={c.policy}
  options={POLICIES}
  onchange={(v) => studio.updateProfile((p) => (p.subject.cast.policy = v))}
/>
{#if c.policy === "activity"}
  <Slider
    label="Activity margin"
    value={c.activityMargin}
    min={1.2}
    max={5}
    step={0.1}
    digits={1}
    unit="×"
    hint="How much more active (motion, stage light, stepping forward) someone must be to take over"
    onchange={(v) => studio.updateProfile((p) => (p.subject.cast.activityMargin = v))}
  />
  <Slider
    label="Return to member 1 after"
    value={c.returnAfterMs}
    min={500}
    max={20000}
    step={250}
    scale={0.001}
    digits={1}
    unit=" s"
    onchange={(v) => studio.updateProfile((p) => (p.subject.cast.returnAfterMs = v))}
  />
{/if}
{#if c.policy !== "director"}
  <Slider
    label="Takeover delay"
    value={c.activityDwellMs}
    min={200}
    max={8000}
    step={100}
    scale={0.001}
    digits={1}
    unit=" s"
    onchange={(v) => studio.updateProfile((p) => (p.subject.cast.activityDwellMs = v))}
  />
  <Slider
    label="Manual cue holds for"
    value={c.manualHoldMs}
    min={0}
    max={60000}
    step={500}
    scale={0.001}
    digits={1}
    unit=" s"
    hint="After you press a number key, automatic switching waits this long"
    onchange={(v) => studio.updateProfile((p) => (p.subject.cast.manualHoldMs = v))}
  />
{/if}
<Slider
  label="Cut instead of pan beyond"
  value={c.cutDistance}
  min={0.1}
  max={1}
  step={0.05}
  scale={100}
  digits={0}
  unit="% of the zone"
  hint="Switching to someone further away than this jumps instead of panning (100% always pans)"
  onchange={(v) => studio.updateProfile((p) => (p.subject.cast.cutDistance = v))}
/>
<Toggle
  label="Two-shot"
  checked={c.twoShot}
  hint="Frame two cast members together when both fit in the vertical shot"
  onchange={(v) => studio.updateProfile((p) => (p.subject.cast.twoShot = v))}
/>
