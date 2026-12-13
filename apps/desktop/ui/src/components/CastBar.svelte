<script lang="ts">
  import { untrack } from "svelte";
  import { studio } from "../lib/studio.svelte";
  import type { CastMemberState, SwitchPolicy } from "../lib/types";
  import Icon from "./Icon.svelte";

  const cast = $derived(studio.cast);
  const settings = $derived(studio.profile.subject.cast);
  const saved = $derived(settings.members);

  const POLICIES: { id: SwitchPolicy; label: string; hint: string }[] = [
    { id: "director", label: "Manual", hint: "Only number keys and clicks switch" },
    {
      id: "priority",
      label: "Priority",
      hint: "Member 1 whenever they are on stage, otherwise the next one",
    },
    {
      id: "activity",
      label: "Auto",
      hint: "Whoever is clearly most active (a solo, a speaker gesturing, the spotlight) takes over; back to member 1 when it calms down",
    },
  ];

  // Keep the profile's saved cast (names, order) in step with the live cast.
  $effect(() => {
    if (!studio.running || cast.length === 0) return;
    const labels = cast.map((m) => m.label);
    const current = untrack(() => studio.profile.subject.cast.members);
    if (labels.join("\u0000") !== current.join("\u0000")) {
      studio.updateProfile((p) => (p.subject.cast.members = labels));
    }
  });

  function remove(member: CastMemberState): void {
    if (cast.length === 1) void studio.lock({ type: "castClear" });
    else void studio.lock({ type: "castRemove", slot: member.slot });
  }
  let editing = $state<number | null>(null);
  let draft = $state("");
  let dragged: number | null = null;

  function cue(member: CastMemberState): void {
    void studio.lock({ type: "castCue", slot: member.slot });
  }

  function startRename(member: CastMemberState): void {
    editing = member.slot;
    draft = member.label;
  }

  function finishRename(): void {
    if (editing !== null && draft.trim() !== "") {
      void studio.lock({ type: "castRename", slot: editing, label: draft.trim() });
    }
    editing = null;
  }

  function focusSelect(node: HTMLInputElement): void {
    node.focus();
    node.select();
  }

  function ondrop(slot: number): void {
    if (dragged !== null && dragged !== slot) {
      void studio.lock({ type: "castMove", slot: dragged, to: slot });
    }
    dragged = null;
  }

  /** Number keys cue cast members anywhere in the app, except while typing. */
  function onwindowkeydown(e: KeyboardEvent): void {
    if (e.metaKey || e.ctrlKey || e.altKey || cast.length === 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest("input, textarea, select, [contenteditable]")) return;
    const slot = Number.parseInt(e.key, 10);
    if (!Number.isInteger(slot) || slot < 1 || slot > cast.length) return;
    e.preventDefault();
    void studio.lock({ type: "castCue", slot });
  }
</script>

<svelte:window onkeydown={onwindowkeydown} />

{#if cast.length > 0}
  <div
    class="flex shrink-0 items-center gap-1.5 overflow-x-auto border-t border-studio-700 bg-studio-850 px-3 py-1.5"
    role="toolbar"
    aria-label="Cast: press 1–{cast.length} to switch"
  >
    <span class="field-label mr-1 shrink-0">Cast</span>
    {#each cast as member (member.slot + ":" + (member.trackId ?? "") + member.label)}
      <div
        class="cast-chip"
        class:cast-active={member.active}
        class:cast-away={!member.visible}
        role="listitem"
        draggable={editing === null}
        ondragstart={() => (dragged = member.slot)}
        ondragover={(e) => e.preventDefault()}
        ondrop={() => ondrop(member.slot)}
      >
        {#if editing === member.slot}
          <span class="cast-key">{member.slot}</span>
          <input
            class="w-24 bg-transparent text-xs outline-none"
            aria-label="Name for cast member {member.slot}"
            maxlength="24"
            bind:value={draft}
            use:focusSelect
            onblur={finishRename}
            onkeydown={(e) => {
              if (e.key === "Enter") finishRename();
              if (e.key === "Escape") editing = null;
            }}
          />
        {:else}
          <button
            type="button"
            class="flex items-center gap-1.5"
            title="{member.placeholder
              ? 'Not placed yet: Shift-click this person in the picture'
              : member.visible
                ? 'Follow'
                : 'Off screen — follow when back'} (key {member.slot}). Double-click to rename, drag to reorder."
            onclick={() => cue(member)}
            ondblclick={() => startRename(member)}
          >
            <span class="cast-key">{member.slot}</span>
            <span class="max-w-28 truncate">{member.label}</span>
            {#if settings.policy === "activity" && member.visible}
              <span class="activity" title="Activity {member.activity.toFixed(2)}">
                <span style:width="{Math.min(100, member.activity * 100)}%"></span>
              </span>
            {/if}
          </button>
        {/if}
        <button
          type="button"
          class="text-studio-500 hover:text-studio-100"
          aria-label="Remove {member.label} from the cast"
          onclick={() => remove(member)}
        >
          <Icon name="close" size={10} />
        </button>
      </div>
    {/each}
    <div class="seg ml-auto shrink-0" role="group" aria-label="Cast switching">
      {#each POLICIES as policy (policy.id)}
        <button
          type="button"
          title={policy.hint}
          aria-pressed={settings.policy === policy.id}
          onclick={() => studio.updateProfile((p) => (p.subject.cast.policy = policy.id))}
        >
          {policy.label}
        </button>
      {/each}
    </div>
    <button
      type="button"
      class="shrink-0 text-[11px] text-studio-400 hover:text-studio-100"
      onclick={() => studio.lock({ type: "castClear" })}
    >
      Clear
    </button>
  </div>
{:else if !studio.running && saved.length > 0}
  <div
    class="flex shrink-0 items-center gap-2 border-t border-studio-700 bg-studio-850 px-3 py-1.5 text-[11px] text-studio-400"
  >
    <span class="field-label">Saved cast</span>
    <span class="truncate">{saved.map((name, i) => `${i + 1} ${name}`).join(" · ")}</span>
    <span class="ml-auto shrink-0">Start the preview, then Shift-click each person</span>
  </div>
{/if}

<style>
  .cast-chip {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.4rem;
    border: 1px solid var(--color-studio-600);
    border-radius: 999px;
    padding: 0.15rem 0.5rem 0.15rem 0.2rem;
    font-size: 0.75rem;
    color: var(--color-studio-200);
    background-color: var(--color-studio-800);
    cursor: grab;
  }

  .cast-active {
    border-color: var(--color-frame-green);
    color: var(--color-frame-green);
  }

  .cast-away {
    opacity: 0.5;
  }

  .activity {
    display: inline-block;
    width: 1.75rem;
    height: 0.25rem;
    overflow: hidden;
    border-radius: 999px;
    background-color: var(--color-studio-700);
  }

  .activity > span {
    display: block;
    height: 100%;
    background-color: currentColor;
  }

  .cast-key {
    display: inline-flex;
    width: 1.15rem;
    height: 1.15rem;
    align-items: center;
    justify-content: center;
    border-radius: 999px;
    font-size: 0.65rem;
    font-weight: 700;
    color: var(--color-studio-950);
    background-color: var(--color-studio-300);
  }

  .cast-active .cast-key {
    background-color: var(--color-frame-green);
  }
</style>
