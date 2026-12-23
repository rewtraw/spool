<script lang="ts">
  // A setting that is a folder on the machine Spool runs on: typed, or chosen by looking.
  import Folders from './Folders.svelte';

  let { label, value = $bindable(''), optional = '', hint = '', placeholder = 'None', list = undefined }: { label: string; value: string; optional?: string; hint?: string; placeholder?: string; list?: string } = $props();
  let looking = $state(false);
  let at = $state('');
</script>

<div class="folder">
  <span>{label}{#if optional}{' '}<span class="faint">({optional})</span>{/if}</span>
  <div class="row">
    <input class="input mono grow" bind:value aria-label={label} {placeholder} {list} autocomplete="off" autocapitalize="none" spellcheck="false" />
    <button class="btn" type="button" aria-expanded={looking} onclick={() => (looking = !looking)}>{looking ? 'Close' : 'Browse'}</button>
  </div>
  {#if looking}
    <div class="look">
      <Folders start={value} onlook={(l) => (at = l?.at ?? '')} />
      <div><button class="btn small primary" type="button" disabled={!at} onclick={() => ((value = at), (looking = false))}>Use {at ? at.split('/').pop() : 'this folder'}</button></div>
    </div>
  {/if}
  {#if hint}<span class="hint">{hint}</span>{/if}
</div>

<style>
  .folder {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }
  .folder > span:first-child {
    color: var(--muted);
    font-size: 13px;
  }
  .look {
    display: grid;
    gap: 8px;
    padding: 10px;
    border: 1px solid var(--line);
    border-radius: 10px;
  }
  .row {
    min-width: 0;
  }
  .row .input {
    min-width: 0;
  }
</style>
