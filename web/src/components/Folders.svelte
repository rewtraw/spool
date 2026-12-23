<script lang="ts">
  // Choosing a folder on the machine Spool runs on, by looking through them rather than
  // typing a path. It says how much room each has, and what of a library is in it already.
  import { api } from '../lib/api';
  import { untrack } from 'svelte';
  import { bytes } from '../lib/format';

  type Look = { at: string; up?: string | null; folders: string[]; free?: number; problem?: string | null; plan?: Record<string, { path: string; there: boolean }> };
  // `start` is the folder to begin in; `whole` has a folder that is one part of a library taken
  // for the place of all of it.
  let { onlook, start = '', whole = false }: { onlook: (l: Look | null) => void; start?: string; whole?: boolean } = $props();
  let look = $state<Look | null>(null);
  let typed = $state('');
  let error = $state('');
  let seq = 0;

  async function open(at: string) {
    const mine = ++seq;
    error = '';
    try {
      const r = await api.get<Look>(`/folders?at=${encodeURIComponent(at)}${whole ? '&whole' : ''}`);
      if (mine !== seq) return;
      look = r;
      typed = r.at;
      onlook(r.at ? r : null);
    } catch (e: any) {
      if (mine === seq) error = e.message;
    }
  }
  // One that is not there any more is no place to begin.
  api.get<Look>(`/folders?at=${encodeURIComponent(untrack(() => start))}`).then((r) => open(r.folders.length || !r.problem ? r.at : '')).catch(() => open(''));
  let was = untrack(() => whole);
  $effect(() => {
    if (whole !== was && look?.at) open(look.at);
    was = whole;
  });
  const name = (p: string) => (look?.at ? p.split('/').pop() : p);
</script>

<div class="folders">
  <div class="row">
    <input class="input mono grow" bind:value={typed} placeholder="Choose below, or type a path" aria-label="Folder" autocomplete="off" spellcheck="false" onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); open(typed); } }} />
    <button class="btn" type="button" onclick={() => open(typed)}>Open</button>
  </div>
  {#if error}<p class="bad small" role="alert">{error}</p>{/if}
  {#if look}
    <ul>
      {#if look.at}<li><button type="button" onclick={() => open(look?.up && look.up !== '/' ? look.up : '')}><span aria-hidden="true">↑</span> Back</button></li>{/if}
      {#each look.folders as f (f)}<li><button type="button" class="truncate" onclick={() => open(f)}><svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="M3 5h6l2 2h10v12H3z" fill="currentColor" /></svg>{name(f)}</button></li>{/each}
      {#if !look.folders.length}<li class="faint small none">{look.at ? 'No folders in it.' : 'No disks were found. Type the path of a folder above.'}</li>{/if}
    </ul>
    {#if look.at && look.free != null}<div class="faint small">{bytes(look.free)} free here</div>{/if}
  {/if}
</div>

<style>
  .folders {
    display: grid;
    gap: 8px;
    min-width: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 4px;
    max-height: 216px;
    overflow-y: auto;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--bg);
  }
  li button {
    display: flex;
    align-items: center;
    gap: 9px;
    width: 100%;
    min-height: 34px;
    padding: 0 9px;
    background: none;
    border: 0;
    border-radius: 6px;
    text-align: left;
    color: var(--text);
  }
  li svg {
    flex: none;
    color: var(--faint);
  }
  @media (hover: hover) {
    li button:hover {
      background: var(--raised);
    }
  }
  .none {
    padding: 9px;
  }
  .bad {
    color: var(--bad);
  }
</style>
