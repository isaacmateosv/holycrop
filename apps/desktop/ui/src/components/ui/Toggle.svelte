<script lang="ts">
  interface Props {
    label: string;
    checked: boolean;
    hint?: string;
    disabled?: boolean;
    onchange: (checked: boolean) => void;
  }

  let { label, checked, hint, disabled = false, onchange }: Props = $props();
</script>

<label class="flex cursor-pointer items-start justify-between gap-3" class:opacity-50={disabled}>
  <span class="min-w-0">
    <span class="block text-xs text-studio-200">{label}</span>
    {#if hint}<span class="hint block">{hint}</span>{/if}
  </span>
  <input
    type="checkbox"
    role="switch"
    class="toggle"
    {checked}
    {disabled}
    onchange={(e) => onchange(e.currentTarget.checked)}
  />
</label>
