<script lang="ts">
  // People: serving the library to players, and the people who play: an account for each,
  // the players each is signed in on, what they have watched, and what they asked for.
  import { api } from '../../lib/api';
  import { act, app, toast } from '../../lib/state.svelte';
  import { ago, duration } from '../../lib/format';
  import { copy } from '../../lib/save';

  import { conf, loadSettings, saveSettings } from '../../lib/settings.svelte';
  const general = $derived(conf.g);
  let door = $state<any>(null);
  let people = $state<any>({ accounts: [], recent: [] });
  let asks = $state<any[]>([]);
  let fresh = $state({ name: '', password: '' });
  // What is being typed for an account before it is saved, by the account's number.
  let edits = $state<Record<number, { name: string; password: string }>>({});

  async function loadPeople() {
    const [p, a] = await Promise.all([api.get<any>('/accounts').catch(() => people), api.get<any[]>('/asks').catch(() => asks)]);
    for (const one of p.accounts) edits[one.id] ??= { name: one.name, password: '' };
    people = p;
    asks = a;
  }
  async function load() {
    await loadSettings();
    door = await api.get('/players').catch(() => null);
    await loadPeople();
  }
  load().catch(() => {});
  $effect(() => {
    const timer = setInterval(loadPeople, 5000);
    return () => clearInterval(timer);
  });

  // The key a phone's shortcut gives Spool, at hand before Copy is pressed: a phone copies
  // only in the moment of the press.
  let key = $state('');
  let showKey = $state(false);
  api.get<{ key: string }>('/key').then((r) => (key = r.key)).catch(() => {});
  function copyKey() {
    if (key && copy(key)) toast('The key is copied. Paste it into the shortcut’s X-Api-Key header.');
    else toast('It could not be copied: show it and copy it by hand.', 'error');
  }

  async function saveDoor() {
    await saveSettings({ players_enabled: general.players_enabled });
    // The players' door follows the settings within a few seconds.
    setTimeout(load, 4000);
  }
  async function saveSharing() {
    await saveSettings({ share_address: general.share_address.trim().replace(/\/+$/, '') });
  }
  async function saveHosts() {
    await saveSettings({ hosts: general.hosts.trim() });
  }
  async function add() {
    if ((await act(() => api.post('/accounts', fresh), `${fresh.name.trim()} can sign in now`)) === undefined) return;
    fresh = { name: '', password: '' };
    loadPeople();
  }
  async function change(a: any, what: Record<string, unknown>, said: string) {
    if ((await act(() => api.put(`/accounts/${a.id}`, what), said)) === undefined) return;
    edits[a.id].password = '';
    // What you may do yourself changed: the app is drawn again for it.
    if (a.id === app.me?.id && ('manages' in what || 'enabled' in what)) return location.reload();
    loadPeople();
  }
  async function remove(a: any) {
    if (!confirm(`Remove ${a.name}?\n\nWhat ${a.name} has watched and played is removed with the account, and its players are signed out. The library is not touched.`)) return;
    if ((await act(() => api.del(`/accounts/${a.id}`), `${a.name} was removed`)) !== undefined) loadPeople();
  }
  async function fromPlex(a: any) {
    if (!confirm(`Bring what was watched in Plex to ${a.name}?\n\nFilms and episodes Plex has as watched are marked watched for ${a.name}, and ones stopped part-way can be carried on from the same place. Nothing ${a.name} has watched here is unmarked.\n\nPlex answers for whoever its token belongs to, so this is that person's history.`)) return;
    const r = await act(() => api.post<any>(`/accounts/${a.id}/plex`));
    if (r) toast(r.films + r.episodes + r.resumed ? `Marked ${r.films} films and ${r.episodes} episodes watched, and kept the place in ${r.resumed} more` : 'Plex had nothing watched that was not already marked here');
  }
  async function answer(a: any, how: 'add' | 'decline') {
    if ((await act(() => api.post(`/asks/${a.id}/${how}`), how === 'add' ? `Added ${a.title}. Looking for it.` : `${a.account} is told: not this time`)) !== undefined) loadPeople();
  }
  async function clearAsk(a: any) {
    if ((await act(() => api.del(`/asks/${a.id}`))) !== undefined) loadPeople();
  }
  const standing: Record<string, [string, string]> = { asked: ['Waiting for an answer', 'warn'], coming: ['On its way', 'accent'], ready: ['Ready to play', 'ok'], declined: ['Turned down', ''], gone: ['No longer in the library', ''] };
  async function signOut(a: any, device: string) {
    if ((await act(() => api.del(`/accounts/${a.id}/devices/${device}`), 'Signed out')) !== undefined) loadPeople();
  }

  // What an account held to compact versions would not see while away.
  const lacking = $derived.by(() => {
    const w = people.without_compact ?? { films: 0, episodes: 0 };
    return [w.films ? `${w.films} ${w.films === 1 ? 'film' : 'films'}` : '', w.episodes ? `${w.episodes} ${w.episodes === 1 ? 'episode' : 'episodes'}` : ''].filter(Boolean).join(' and ');
  });
  const summed = (a: any) =>
    a.totals.plays
      ? [`${duration(a.totals.seconds)} watched`, a.totals.seconds_lately > 0 ? `${duration(a.totals.seconds_lately)} this week` : '', `${a.totals.titles} ${a.totals.titles === 1 ? 'title' : 'titles'}`, `last played ${ago(a.totals.last_at)}`].filter(Boolean).join(' · ')
      : 'Nothing played yet';
</script>

{#if general}
  <form class="stack form" onsubmit={(e) => { e.preventDefault(); saveDoor(); }}>
    <fieldset class="card">
      <legend>Players</legend>
      <p class="muted">Spool can serve the library to a player on a television or a phone, such as Infuse on Apple TV. It answers as a Jellyfin server would: the player shows Spool's posters and details, plays each file as it is, and tells Spool what has been watched. Nothing is converted, so the player has to be able to play the files itself.</p>
      <label class="check"><input type="checkbox" bind:checked={general.players_enabled} /> Serve the library to players</label>
      {#if general.players_enabled}
        <p class="muted">In the player, add a media server of the Jellyfin kind. On the same network it should appear by itself as <b>Spool</b>; otherwise give it the address <code>{location.hostname}:{(door?.port ?? 8096)}</code>, and sign in as one of the people below. A player that shows a list of people to choose from is given their names.{#if door?.status}{' '}{door.status}{/if}</p>
        <p class="muted">The same address in a browser, <a href="http://{location.hostname}:{(door?.port ?? 8096)}/" target="_blank" rel="noreferrer"><code>http://{location.hostname}:{(door?.port ?? 8096)}</code></a>, is where the people below ask for a film or a series the library has not got, and see when it is ready to play.</p>
      {/if}
      <div><button class="btn primary" type="submit">Save</button></div>
    </fieldset>
  </form>

  <form class="stack form" onsubmit={(e) => { e.preventDefault(); saveSharing(); }}>
    <fieldset class="card">
      <legend>Sharing</legend>
      <p class="muted">A channel's video, or a clip, can be given a link that plays it for anyone on the internet, without signing in, until it is no longer shared. Spool serves shared videos alone, from a door of their own on port <code>7980</code> that only this machine can reach; a tunnel, such as Cloudflare's, carries a public address to it. Nothing else of Spool can be reached that way.</p>
      <label>Public address <input class="input" placeholder="https://v.example.com" bind:value={general.share_address} /></label>
      <p class="faint small">Empty, nothing is shared. What is shared is listed under Shared.</p>
      <div><button class="btn primary" type="submit">Save</button></div>
    </fieldset>
  </form>

  <form class="stack form" onsubmit={(e) => { e.preventDefault(); saveHosts(); }}>
    <fieldset class="card">
      <legend>Names Spool answers to</legend>
      <p class="muted">Its address and its names on this network always work. Behind a reverse proxy, or at a name of your own, give the name here; any other is refused, so that no web page can pass itself off as Spool.</p>
      <label class="field">Other names<input class="input mono" placeholder="spool.example.com" bind:value={general.hosts} autocomplete="off" autocapitalize="none" /></label>
      <div><button class="btn primary" type="submit">Save</button></div>
    </fieldset>
  </form>

  <div class="stack form">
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

    <fieldset class="card">
      <legend>People</legend>
      <p class="muted">Everyone has an account of their own: a name and a password to sign in with, here in a browser and in a player alike. What each has watched, where they stopped and what comes next are theirs, and nobody else's change when they watch something. Someone who runs Spool can change everything here; anyone else can browse the library, mark what they have watched and ask for more.</p>
      {#each people.accounts as a (a.id)}
        <div class="place">
          <div class="row wrap">
            <b>{a.name}</b>
            <span class="small" class:warn={!a.enabled}>{[a.manages ? 'runs Spool' : '', a.enabled ? '' : 'may not sign in', a.has_password ? '' : 'no password', a.devices.length ? `signed in on ${a.devices.length} ${a.devices.length === 1 ? 'player' : 'players'}` : 'not signed in anywhere'].filter(Boolean).join(' · ')}</span>
          </div>
          {#each a.playing as p}
            <div class="small"><span class="chip accent">Playing</span> <a href="#/title/{p.title_id}">{p.title}</a>{p.device ? ` on ${p.device}` : ''}, {p.from ? `from ${p.from}` : 'through this Spool'}</div>
          {/each}
          <div class="small muted">{summed(a)}</div>
          <details>
            <summary class="small">Name, password and players</summary>
            <div class="cols">
              <label class="field">Name<input class="input" bind:value={edits[a.id].name} autocomplete="off" /></label>
              <label class="field">New password<input class="input" type="password" bind:value={edits[a.id].password} autocomplete="new-password" placeholder={a.has_password ? 'Unchanged' : 'None'} /><span class="hint">A new password signs {a.name} out of every player and browser{app.me?.id === a.id ? ' but this one' : ''}.</span></label>
            </div>
            <div class="row wrap">
              <button class="btn small" type="button" disabled={!edits[a.id].name.trim() || edits[a.id].name.trim() === a.name} onclick={() => change(a, { name: edits[a.id].name }, 'Renamed')}>Rename</button>
              <button class="btn small" type="button" disabled={!edits[a.id].password} onclick={() => change(a, { password: edits[a.id].password }, 'Password changed')}>Set password</button>
              {#if a.has_password}<button class="btn small ghost" type="button" onclick={() => confirm(`Let ${a.name} sign in with no password?\n\nAnyone who can reach Spool and knows the name could then sign in as ${a.name}.`) && change(a, { password: '' }, 'Password removed')}>Remove password</button>{/if}
              <button class="btn small ghost" type="button" onclick={() => change(a, { enabled: !a.enabled }, a.enabled ? `${a.name} may no longer sign in` : `${a.name} may sign in again`)}>{a.enabled ? 'Stop sign-in' : 'Allow sign-in'}</button>
              {#if general.secrets?.plex_token && general.plex_on}<button class="btn small ghost" type="button" onclick={() => fromPlex(a)}>Bring watched from Plex</button>{/if}
              <span class="grow"></span>
              <button class="btn small ghost danger" type="button" onclick={() => remove(a)}>Remove {a.name}</button>
            </div>
            <label class="check small"><input type="checkbox" checked={a.manages} onchange={(e) => change(a, { manages: e.currentTarget.checked }, e.currentTarget.checked ? `${a.name} runs Spool` : `${a.name} can watch and ask, and change nothing else`)} /> {a.name} runs Spool: settings, downloads and deleting</label>
            <label class="check small"><input type="checkbox" checked={a.adds} onchange={(e) => change(a, { adds: e.currentTarget.checked }, e.currentTarget.checked ? `What ${a.name} asks for is added at once` : `What ${a.name} asks for waits for you`)} /> Add what {a.name} asks for at once, without waiting for an answer</label>
            <label class="check small"><input type="checkbox" checked={a.compact_away} onchange={(e) => change(a, { compact_away: e.currentTarget.checked }, e.currentTarget.checked ? `Away from home, ${a.name} gets compact versions only` : `${a.name} gets everything, at home and away`)} /> Away from home, give {a.name} compact versions only</label>
            {#if a.compact_away}<p class="hint">{lacking ? `${lacking} have no compact version, and are hidden from ${a.name} while away.` : 'Everything has a compact version, so nothing is hidden.'} <a href="#/settings/preferences">Compact versions</a></p>{/if}
            {#if a.devices.length}
              <div class="list">
                {#each a.devices as d (d.id)}
                  <div class="row wrap small">
                    <span><b>{d.name || 'A player'}</b>{d.client ? ` · ${d.client}` : ''}</span>
                    <span class="muted">{d.seen_at ? `seen ${ago(d.seen_at)}` : `not seen since ${ago(d.created_at)}`}</span>
                    <span class="grow"></span>
                    <button class="btn small ghost" type="button" onclick={() => signOut(a, d.id)}>Sign out</button>
                  </div>
                {/each}
              </div>
              <p class="hint">A player not seen for ninety days is signed out.</p>
            {/if}
          </details>
        </div>
      {/each}
      {#if !people.accounts.length}<p class="small warn">Nobody can sign in yet. Add someone below.</p>{/if}
      <div class="place">
        <div class="cols">
          <label class="field">Name<input class="input" bind:value={fresh.name} autocomplete="off" placeholder="Someone new" /></label>
          <label class="field">Password<input class="input" type="password" bind:value={fresh.password} autocomplete="new-password" /><span class="hint">Without one, anyone on this network who knows the name can sign in as them.</span></label>
        </div>
        <div><button class="btn" type="button" disabled={!fresh.name.trim()} onclick={add}>Add this person</button></div>
      </div>
    </fieldset>

    <fieldset class="card">
      <legend>Asked for</legend>
      {#if asks.length}
        <div class="list">
          {#each asks as a (a.id)}
            <div class="row wrap small">
              <span class="muted">{ago(a.asked_at)}</span>
              <span><b>{a.account}</b> asked for {#if a.title_id}<a href="#/title/{a.title_id}">{a.title}</a>{:else}{a.title}{/if}{a.year ? ` (${a.year})` : ''}</span>
              <span class="chip {standing[a.status]?.[1] ?? ''}">{standing[a.status]?.[0] ?? a.status}{a.status === 'ready' && a.kind === 'series' && a.of ? ` · ${a.have} of ${a.of}` : ''}</span>
              <span class="grow"></span>
              {#if a.status === 'asked'}
                <button class="btn small primary" type="button" onclick={() => answer(a, 'add')}>Add it</button>
                <button class="btn small ghost" type="button" onclick={() => answer(a, 'decline')}>Not this time</button>
              {:else}
                <button class="btn small ghost" type="button" onclick={() => clearAsk(a)}>Clear</button>
              {/if}
            </div>
          {/each}
        </div>
      {:else}
        <p class="muted">Nothing has been asked for. Anyone with an account can ask at the players' address in a browser.</p>
      {/if}
    </fieldset>

    <fieldset class="card">
      <legend>Lately</legend>
      {#if people.recent.length}
        <div class="list">
          {#each people.recent as r (r.play.id)}
            <div class="row wrap small">
              <span class="muted">{ago(r.play.started_at)}</span>
              <span><b>{r.account}</b> played <a href="#/title/{r.play.title_id}">{r.play.title}</a></span>
              <span class="muted">{[r.play.device ? `on ${r.play.device}` : '', r.play.source ? `from ${r.play.source}` : 'through this Spool', `for ${duration(r.play.seconds)}`, r.play.finished ? 'to the end' : ''].filter(Boolean).join(' · ')}</span>
            </div>
          {/each}
        </div>
      {:else}
        <p class="muted">Nothing has been played since accounts were kept.</p>
      {/if}
    </fieldset>
  </div>
{/if}

<style>
  .key {
    overflow-wrap: anywhere;
    user-select: all;
  }
</style>
