<script lang="ts">
  // Where a library is, or is to be: one folder is chosen and the rest is worked out from what
  // is in it, or beside it when it is the films folder itself. Each part can be put elsewhere
  // or left out before anything is made.
  import Folders from './Folders.svelte';
  import FolderField from './FolderField.svelte';

  type Part = { path: string | null; there: boolean; problem?: string | null };
  let { onuse, busy = false, wrong = '' }: { onuse: (folders: Record<string, string>, there: boolean) => void; busy?: boolean; wrong?: string } = $props();
  const PARTS: [string, string][] = [['movie_root', 'Films'], ['series_root', 'Series'], ['music_root', 'Music'], ['audiobook_root', 'Audiobooks'], ['video_root', 'Videos'], ['downloads_dir', 'Downloads']];
  const nameOf = (k: string) => PARTS.find((p) => p[0] === k)?.[1].toLowerCase() ?? '';
  let look = $state<any>(null);
  let whole = $state(false);
  // Parts put somewhere else by hand; an empty one is left out.
  let own = $state<Record<string, string>>({});
  let changing = $state<string | null>(null);
  let seen = '';
  function looked(l: any) {
    // Another folder is another plan.
    if (l?.at !== seen) (own = {}), (changing = null), (whole = false);
    seen = l?.at ?? '';
    look = l;
  }
  const at = (k: string): string => own[k] ?? look?.plan?.[k]?.path ?? '';
  const part = (k: string): Part => (own[k] === undefined ? (look?.plan?.[k] ?? { path: null, there: false }) : { path: own[k] || null, there: false });
  const problems = $derived(look?.plan ? PARTS.filter(([k]) => part(k).problem).map(([k]) => part(k).problem as string) : []);
  const ready = $derived(!!look?.plan && !problems.length && !!(at('movie_root') || at('series_root')));
  const use = () => onuse(Object.fromEntries(PARTS.map(([k]) => [k, at(k)])), !!(look.plan.movie_root.there || look.plan.series_root.there || own.movie_root || own.series_root));
</script>

<Folders {whole} onlook={looked} />
{#if look?.plan}
  {#if look.is}
    <p class="note">This looks like your <b>{nameOf(look.is)}</b> folder, so it is used for those, and the rest is beside it. <button class="link" type="button" onclick={() => (whole = true)}>Put the whole library inside it instead</button></p>
  {:else if look.part}
    <p class="note">The whole library goes inside this folder. <button class="link" type="button" onclick={() => (whole = false)}>Use it for {nameOf(look.part)} only</button></p>
  {/if}
  <div class="plan">
    {#each PARTS as [k, label] (k)}
      {@const p = part(k)}
      <div class="part">
        <span class="muted">{label}</span>
        <span class="mono break">{p.path ?? 'Left out'}</span>
        {#if own[k] === undefined && p.path}<span class="chip" class:ok={p.there && !p.problem} class:bad={p.problem}>{p.problem ? 'cannot be used' : p.there ? 'there already' : 'will be made'}</span>{:else}<span></span>{/if}
        <button class="link" type="button" aria-expanded={changing === k} onclick={() => { own[k] ??= p.path ?? ''; changing = changing === k ? null : k; }}>{changing === k ? 'Done' : 'Change'}</button>
      </div>
      {#if changing === k}<FolderField label={`Where ${label.toLowerCase()} go`} placeholder="Left out" bind:value={own[k]} />{/if}
    {/each}
  </div>
  {#each [...new Set(problems)] as why}<p class="wrong">{why}.</p>{/each}
  <p class="faint small">Nothing already there is changed.</p>
{:else if look?.problem}<p class="wrong">{look.problem}.</p>{/if}
{#if wrong}<p class="wrong" role="alert">{wrong}</p>{/if}
<div><button class="btn primary" type="button" disabled={!ready || busy} onclick={use}>{busy ? 'Saving…' : look?.is ? 'Use these folders' : 'Use this folder'}</button></div>

<style>
  p {
    margin: 0;
  }
  .note {
    font-size: 14px;
  }
  .plan {
    display: grid;
    gap: 7px;
    font-size: 13.5px;
  }
  .part {
    display: grid;
    grid-template-columns: 90px minmax(0, 1fr) auto auto;
    gap: 10px;
    align-items: center;
  }
  .break {
    overflow-wrap: anywhere;
  }
  .wrong {
    color: var(--bad);
    font-size: 14px;
  }
  .link {
    padding: 0;
    background: none;
    border: 0;
    color: var(--accent);
    font: inherit;
    font-weight: 550;
  }
  @media (max-width: 760px) {
    .part {
      grid-template-columns: minmax(0, 1fr) auto auto;
      gap: 2px 10px;
    }
    .part .mono {
      grid-column: 1 / -1;
      grid-row: 2;
    }
  }
</style>
