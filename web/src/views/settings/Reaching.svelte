<script lang="ts">
  // Reaching Spool from elsewhere: other names it is asked for by, links that play a video for
  // anyone, and the phone's share sheet.
  import { api } from '../../lib/api';
  import { toast } from '../../lib/state.svelte';
  import { copy } from '../../lib/save';
  import { conf, saveSettings } from '../../lib/settings.svelte';
  const general = $derived(conf.g);

  // The key a phone's shortcut gives Spool, at hand before Copy is pressed: a phone copies
  // only in the moment of the press.
  let key = $state('');
  let showKey = $state(false);
  api.get<{ key: string }>('/key').then((r) => (key = r.key)).catch(() => {});
  function copyKey() {
    if (key && copy(key)) toast('The key is copied. Paste it into the shortcut’s X-Api-Key header.');
    else toast('It could not be copied: show it and copy it by hand.', 'error');
  }

  async function saveSharing() {
    await saveSettings({ share_address: general.share_address.trim().replace(/\/+$/, '') });
  }
  async function saveHosts() {
    await saveSettings({ hosts: general.hosts.trim() });
  }
</script>

{#if general}
  <form onsubmit={(e) => { e.preventDefault(); saveSharing(); }}>
    <fieldset class="card">
      <legend>Sharing</legend>
      <p class="muted">A channel's video, or a clip, can be given a link that plays it for anyone on the internet, without signing in, until it is no longer shared. Spool serves shared videos alone, from a door of their own on port <code>7980</code> that only this machine can reach; a tunnel, such as Cloudflare's, carries a public address to it. Nothing else of Spool can be reached that way.</p>
      <label>Public address <input class="input" placeholder="https://v.example.com" bind:value={general.share_address} /></label>
      <p class="faint small">Empty, nothing is shared. What is shared is listed under Shared.</p>
      <div><button class="btn primary" type="submit">Save</button></div>
    </fieldset>
  </form>

  <form onsubmit={(e) => { e.preventDefault(); saveHosts(); }}>
    <fieldset class="card">
      <legend>Names Spool answers to</legend>
      <p class="muted">Its address and its names on this network always work. Behind a reverse proxy, or at a name of your own, give the name here; any other is refused, so that no web page can pass itself off as Spool.</p>
      <label class="field">Other names<input class="input mono" placeholder="spool.example.com" bind:value={general.hosts} autocomplete="off" autocapitalize="none" /></label>
      <div><button class="btn primary" type="submit">Save</button></div>
    </fieldset>
  </form>

  <fieldset class="card">
    <legend>Phone shortcut</legend>
    <p class="muted">A shortcut on an iPhone or iPad sends Spool whatever is shared to it: a video on X or YouTube, a channel, an account. Spool fetches it and files it under its channel. Copy the key, then add the shortcut: it asks for the key once, and for this address, <code>{location.origin}</code>. After that, <b>Grab with Spool</b> is in the share sheet.</p>
    <p class="faint small">The key lets whatever holds it run Spool: keep it in the shortcut and nowhere else. The phone has to reach this address, as over Tailscale.</p>
    <div class="row wrap">
      <button class="btn primary" type="button" onclick={copyKey}>Copy key</button>
      <a class="btn" href="/grab-with-spool.shortcut" download="Grab with Spool.shortcut">Add the shortcut</a>
      <button class="btn ghost" type="button" onclick={() => (showKey = !showKey)}>{showKey ? 'Hide' : 'Show'} key</button>
      {#if showKey && key}<code class="mono small key">{key}</code>{/if}
    </div>
  </fieldset>
{/if}

<style>
  .key {
    overflow-wrap: anywhere;
    user-select: all;
  }
</style>
