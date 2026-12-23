<script lang="ts">
  // How a module stands, in its own words, with how far it has got and what it offers to do.
  let { m, onaction }: { m: any; onaction?: (task: string) => void } = $props();
  const s = $derived(m.standing);
</script>

{#if s.trouble}<div class="small"><span class="chip warn">{s.ok ? 'Note' : 'Trouble'}</span> {s.trouble}</div>{/if}
{#if s.line}<div class="small">{#if s.ok}<span class="chip ok">Working</span> {/if}<span class:muted={!s.ok}>{s.line}</span></div>{/if}
{#if s.progress != null}<div class="progress"><i style="width: {Math.min(100, Math.round(100 * s.progress))}%"></i></div>{/if}
{#each s.details as d}<div class="faint small">{d}</div>{/each}
{#if s.action && onaction}<div><button class="btn small" type="button" onclick={() => onaction?.(s.action[0])}>{s.action[1]}</button></div>{/if}
