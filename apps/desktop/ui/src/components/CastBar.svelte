<script lang="ts">
  import { studio } from "../lib/studio.svelte";
  import type { CastMemberState } from "../lib/types";
  import Icon from "./Icon.svelte";

  const cast = $derived(studio.cast);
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
            title="{member.visible
              ? 'Follow'
              : 'Off screen — follow when back'} (key {member.slot}). Double-click to rename, drag to reorder."
            onclick={() => cue(member)}
            ondblclick={() => startRename(member)}
          >
            <span class="cast-key">{member.slot}</span>
            <span class="max-w-28 truncate">{member.label}</span>
          </button>
        {/if}
        <button
          type="button"
          class="text-studio-500 hover:text-studio-100"
          aria-label="Remove {member.label} from the cast"
          onclick={() => studio.lock({ type: "castRemove", slot: member.slot })}
        >
          <Icon name="close" size={10} />
        </button>
      </div>
    {/each}
    <button
      type="button"
      class="ml-auto shrink-0 text-[11px] text-studio-400 hover:text-studio-100"
      onclick={() => studio.lock({ type: "castClear" })}
    >
      Clear cast
    </button>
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
