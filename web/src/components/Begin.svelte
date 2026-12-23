<script lang="ts">
  // A new Spool's home page: what it needs, each a card that is done where it stands, in any
  // order. A card tries what it is given before keeping it, and folds to one line when it works.
  import { api } from '../lib/api';
  import { app, act, loadProfiles, loadStatus } from '../lib/state.svelte';
  import { saveSettings } from '../lib/settings.svelte';
  import { bytes } from '../lib/format';
  import LibraryPlan from './LibraryPlan.svelte';

  let { items, onchange }: { items: any[]; onchange: () => void } = $props();
  const of = (id: string) => items.find((i) => i.id === id);
  const left = $derived(items.filter((i) => !i.done).length);
  // Open: the first thing left to do, until someone opens another.
  let opened = $state<string | null>(null);
  const open = $derived(opened ?? items.find((i) => !i.done)?.id ?? '');
  const toggle = (id: string) => (opened = open === id ? '' : id);
  /** Something was given: fold its card and open the next. */
  function did() {
    opened = null;
    onchange();
    loadStatus();
  }

  let g = $state<any>(null);
  const loadG = () => api.get('/settings').then((r) => (g = r)).catch(() => {});
  $effect(() => {
    items;
    loadG();
  });
  let busy = $state('');
  let wrong = $state<Record<string, string>>({});
  async function during(id: string, work: () => Promise<void>) {
    busy = id;
    wrong[id] = '';
    try {
      await work();
    } catch (e: any) {
      wrong[id] = e?.message ?? 'Something went wrong';
    }
    busy = '';
  }

  // ---- the library
  const useFolders = (folders: Record<string, string>, there: boolean) => during('library', async () => {
    const { downloads_dir, ...roots } = folders;
    const s = await api.get<any>('/settings');
    const locations = s.locations.map((l: any) => (l.id === 0 ? { ...l, ...roots } : l));
    await api.patch('/settings', { locations, ...(s.downloads_dir || !downloads_dir ? {} : { downloads_dir }) });
    // What is there already is looked for at once, to be chosen from.
    if (there) await api.post('/locations/0/look').catch(() => {});
    did();
    watchFound();
  });
  // What the look came to: films and shows already on the disk, to be added from here.
  let found = $state<any>(null);
  let timer: ReturnType<typeof setTimeout> | undefined;
  async function watchFound() {
    clearTimeout(timer);
    found = await api.get<any>('/locations/0/found').catch(() => null);
    if (found?.running) timer = setTimeout(watchFound, 1500);
  }
  $effect(() => {
    items;
    watchFound();
    return () => clearTimeout(timer);
  });
  const count = (state: string) => (found?.found ?? []).filter((f: any) => f.state === state).length;
  async function addFound() {
    if ((await act(() => api.post('/locations/0/add', { picks: [], monitor: false }), 'Adding them')) !== undefined) watchFound();
  }
  const main = $derived(g?.locations?.[0]);

  // ---- a provider and an indexer. Those most people have, so an address need not be looked up.
  const PROVIDERS = [['Newshosting', 'news.newshosting.com'], ['Eweka', 'news.eweka.nl'], ['UsenetServer', 'news.usenetserver.com'], ['Easynews', 'news.easynews.com'], ['Frugal Usenet', 'news.frugalusenet.com'], ['Giganews', 'news.giganews.com'], ['Supernews', 'news.supernews.com'], ['Thundernews', 'news.thundernews.com']];
  const INDEXERS = [['NZBgeek', 'https://api.nzbgeek.info'], ['DrunkenSlug', 'https://drunkenslug.com'], ['NZBFinder', 'https://nzbfinder.ws'], ['DOGnzb', 'https://api.dognzb.cr'], ['NinjaCentral', 'https://ninjacentral.co.za']];
  let server = $state({ host: '', username: '', password: '' });
  const useServer = () => during('usenet', async () => {
    const [host, port] = server.host.trim().replace(/^\w+:\/\//, '').replace(/\/.*$/, '').split(':');
    const s = { id: '', name: PROVIDERS.find((p) => p[1] === host)?.[0] ?? '', host, port: Number(port) || 563, tls: Number(port) !== 119, tls_verify: true, username: server.username.trim(), password: server.password, connections: 20, priority: 0, enabled: true, pipeline: 2 };
    const r = await api.post<any>('/servers/test', s);
    if (!r.ok) throw new Error(`${host} said: ${r.message}`);
    const had = await api.get<any>('/settings/servers');
    await api.put('/settings/servers', { servers: [...had.servers, { ...s, priority: had.servers.length }], speed_limit: had.speed_limit });
    server = { host: '', username: '', password: '' };
    did();
  });
  let indexer = $state({ url: '', api_key: '' });
  const useIndexer = () => during('indexer', async () => {
    const url = /^\w+:\/\//.test(indexer.url.trim()) ? indexer.url.trim() : `https://${indexer.url.trim()}`;
    const ix = { name: INDEXERS.find((p) => p[1] === url.replace(/\/+$/, ''))?.[0] ?? new URL(url).hostname.replace(/^(api|www)\./, ''), url, api_key: indexer.api_key.trim() };
    const r = await api.post<any>('/indexers/test', ix);
    if (!r.ok) throw new Error(r.message);
    await api.post('/indexers', ix);
    indexer = { url: '', api_key: '' };
    did();
  });

  // ---- film details
  let key = $state('');
  const useKey = () => during('tmdb', async () => {
    await api.patch('/settings', { tmdb_api_key: key.trim() });
    key = '';
    did();
  });

  // ---- picture
  const PICTURES: [string, string][] = [['Save space', '1080p, tightly packed'], ['Balanced', '1080p at a moderate size'], ['Best picture', '4K when there is one']];
  const named = (name: string, kind: string) => app.profiles.find((p) => p.name === name && p.kind === kind);
  const pictures = $derived(PICTURES.map(([name, say]) => ({ name, say, film: named(name, 'movie'), show: named(name, 'tv') })).filter((p) => p.film && p.show));
  const chosen = $derived(app.profiles.find((p) => p.id === app.status?.default_movie_profile)?.name);
  loadProfiles();
  const pickPicture = (p: any) => saveSettings({ default_movie_profile: p.film.id, default_series_profile: p.show.id }, `New titles: ${p.name}`);

  // ---- from Radarr and Sonarr
  let from = $state({ radarr: { url: '', key: '' }, sonarr: { url: '', key: '' } });
  let folders = $state<Record<string, string>>({});
  let plan = $state<any>(null);
  const lost = $derived((plan?.shelves ?? []).filter((s: any) => !s.here && s.titles));
  const seePlan = () => during('bring', async () => {
    plan = await api.post('/bring/plan', { ...from, folders });
  });
  const bring = () => during('bring', async () => {
    await api.post('/bring', { ...from, folders });
    await loadStatus();
  });
  const bringing = $derived(app.status?.tasks?.import);
  const brought = $derived(!!bringing?.last_message && !bringing.running && !bringing.last_message.startsWith('Failed'));
</script>

{#snippet head(id: string, title: string, done: boolean, line: string)}
  <button class="top" type="button" aria-expanded={open === id} onclick={() => toggle(id)}>
    <span class="tick" class:done aria-hidden="true">{done ? '✓' : ''}</span>
    <span class="grow"><b>{title}</b><span class="line">{line}</span></span>
    <span class="turn" class:on={open === id} aria-hidden="true">›</span>
  </button>
{/snippet}
{#snippet trouble(id: string)}
  {#if wrong[id]}<p class="wrong" role="alert">{wrong[id]}</p>{/if}
{/snippet}

<section class="begin">
  <div>
    <h2>{left === items.length ? 'Welcome to Spool' : left ? `${left} ${left === 1 ? 'thing' : 'things'} left` : 'Ready'}</h2>
    <p class="muted">Spool needs {items.length} things from you. Give them in any order, now or later: each is tried before it is kept.</p>
  </div>

  <div class="card">
    {@render head('library', 'Your library', of('library')?.done, of('library')?.done ? [main?.movie_root, main?.series_root].filter(Boolean).join(' · ') : 'The folder films and series are kept in')}
    {#if open === 'library'}
      <div class="body">
        {#if of('library')?.given}
          <p class="muted small">{of('library')?.done ? '' : of('library')?.detail} Each folder can be changed under <a href="#/settings/storage">Settings, Storage</a>{of('library')?.done ? ', where films and shows already on the disk are brought in' : ''}.</p>
        {:else}
          <p class="muted small">Choose the folder that holds your library, or where a new one should be. A large disk is best.</p>
          <LibraryPlan onuse={useFolders} busy={busy === 'library'} wrong={wrong.library} />
        {/if}
      </div>
    {/if}
  </div>

  {#if found && (found.running || count('new') || (count('unknown') && !of('tmdb')?.done))}
    <div class="card found">
      <span class="grow">
        {#if found.running}<b>{found.step === 'adding' ? 'Adding what is on the disk' : 'Looking at what is on the disk'}</b><span class="line">{found.done} of {found.total || '…'} folders</span>
        {:else if count('unknown') && !of('tmdb')?.done}<b>Films were found on the disk</b><span class="line">They are recognised once Film details, below, has its key.</span>
        {:else}<b>{count('new')} films and series are on the disk already</b><span class="line">Adding them moves and changes nothing.</span>{/if}
      </span>
      {#if !found.running && count('new')}<a class="btn small ghost" href="#/settings/storage">See them</a><button class="btn small primary" type="button" onclick={addFound}>Add them</button>{/if}
    </div>
  {/if}

  <div class="card">
    {@render head('usenet', 'A Usenet provider', of('usenet')?.done, of('usenet')?.done ? 'Signed in' : 'Where downloads come from; a paid subscription, usually a few dollars a month')}
    {#if open === 'usenet'}
      <form class="body" onsubmit={(e) => { e.preventDefault(); useServer(); }}>
        {#if of('usenet')?.done}<p class="muted small">Others can be added under <a href="#/settings/connections?at=usenet">Settings, Connections</a>, along with the number of connections.</p>
        {:else}
          <div class="picks">{#each PROVIDERS as [name, host]}<button class="btn small" type="button" class:on={server.host === host} onclick={() => (server.host = host)}>{name}</button>{/each}</div>
          <div class="cols">
            <label class="field">Address<input class="input mono" bind:value={server.host} placeholder="news.example.com" autocapitalize="none" spellcheck="false" required /></label>
            <label class="field">Username<input class="input mono" bind:value={server.username} autocomplete="off" autocapitalize="none" spellcheck="false" /></label>
            <label class="field">Password<input class="input mono" type="password" bind:value={server.password} autocomplete="new-password" /></label>
          </div>
          {@render trouble('usenet')}
          <div><button class="btn primary" disabled={!server.host.trim() || !!busy}>{busy === 'usenet' ? 'Signing in…' : 'Sign in'}</button></div>
        {/if}
      </form>
    {/if}
  </div>

  <div class="card">
    {@render head('indexer', 'An indexer', of('indexer')?.done, of('indexer')?.done ? 'Answers' : 'The catalogue Spool searches; most have a free or a cheap membership')}
    {#if open === 'indexer'}
      <form class="body" onsubmit={(e) => { e.preventDefault(); useIndexer(); }}>
        {#if of('indexer')?.done}<p class="muted small">A second finds what the first lacks. Add it under <a href="#/settings/connections?at=indexers">Settings, Connections</a>.</p>
        {:else}
          <div class="picks">{#each INDEXERS as [name, url]}<button class="btn small" type="button" class:on={indexer.url === url} onclick={() => (indexer.url = url)}>{name}</button>{/each}</div>
          <div class="cols">
            <label class="field">Address<input class="input mono" bind:value={indexer.url} placeholder="https://api.example.com" autocapitalize="none" spellcheck="false" required /></label>
            <label class="field">API key<input class="input mono" bind:value={indexer.api_key} autocomplete="off" autocapitalize="none" spellcheck="false" /><span class="hint">On your profile or account page there.</span></label>
          </div>
          {@render trouble('indexer')}
          <div><button class="btn primary" disabled={!indexer.url.trim() || !!busy}>{busy === 'indexer' ? 'Asking it…' : 'Add it'}</button></div>
        {/if}
      </form>
    {/if}
  </div>

  <div class="card">
    {@render head('tmdb', 'Film details', of('tmdb')?.done, of('tmdb')?.done ? 'Films can be looked up' : 'A free key from TMDB, for posters and for finding films')}
    {#if open === 'tmdb'}
      <form class="body" onsubmit={(e) => { e.preventDefault(); useKey(); }}>
        {#if of('tmdb')?.done}<p class="muted small">It can be changed under <a href="#/settings/connections?at=tmdb">Settings, Connections</a>.</p>
        {:else}
          <p class="muted small">TMDB gives each person a key of their own: <a href="https://www.themoviedb.org/signup" target="_blank" rel="noreferrer">make an account</a>, then <a href="https://www.themoviedb.org/settings/api" target="_blank" rel="noreferrer">ask for a key</a> for personal use, and paste the one called API Key.</p>
          <label class="field">API key<input class="input mono" bind:value={key} autocomplete="off" autocapitalize="none" spellcheck="false" required /></label>
          {@render trouble('tmdb')}
          <div><button class="btn primary" disabled={!key.trim() || !!busy}>{busy === 'tmdb' ? 'Trying it…' : 'Use it'}</button></div>
        {/if}
      </form>
    {/if}
  </div>

  {#if pictures.length > 1}
    <div class="card">
      {@render head('picture', 'Picture', true, chosen ? `${chosen}, unless you choose otherwise` : 'How good, and how big')}
      {#if open === 'picture'}
        <div class="body">
          <div class="pictures" role="radiogroup" aria-label="Picture">
            {#each pictures as p}
              <button type="button" role="radio" aria-checked={chosen === p.name} class:on={chosen === p.name} onclick={() => pickPicture(p)}>
                <b>{p.name}</b><span class="muted small">{p.say}</span>
                {#if p.film.target_size_gb}<span class="faint small">{p.film.target_size_gb.join('–')} GB a film</span>{/if}
                {#if p.show.target_size_gb}<span class="faint small">{p.show.target_size_gb.join('–')} GB an episode</span>{/if}
              </button>
            {/each}
          </div>
          <p class="faint small">Each title can have its own.</p>
        </div>
      {/if}
    </div>
  {/if}

  <div class="card">
    {@render head('bring', 'Coming from Radarr or Sonarr?', brought, bringing?.running ? 'Bringing the library over…' : bringing?.last_message || 'Bring over your films, series and what you still want. Optional')}
    {#if open === 'bring'}
      <form class="body" onsubmit={(e) => { e.preventDefault(); plan && !lost.length ? bring() : seePlan(); }}>
        {#if brought}
          <p class="muted small">Spool is paused, so that two programs do not look after the same folders. Stop Radarr and Sonarr, then set it going from the top of this page.</p>
        {:else}
          <p class="muted small">Spool reads from them and changes nothing there or on the disk. The API key of each is under its Settings, General.</p>
          {#each [['radarr', 'Radarr', '7878'], ['sonarr', 'Sonarr', '8989']] as [id, name, port]}
            <div class="cols">
              <label class="field">{name}'s address<input class="input mono" bind:value={(from as any)[id].url} oninput={() => (plan = null)} placeholder={`http://192.168.1.10:${port}`} autocapitalize="none" spellcheck="false" /></label>
              <label class="field">{name}'s API key<input class="input mono" bind:value={(from as any)[id].key} oninput={() => (plan = null)} autocomplete="off" autocapitalize="none" spellcheck="false" /></label>
            </div>
          {/each}
          {#if plan}
            <p><b>{plan.movies} {plan.movies === 1 ? 'film' : 'films'} and {plan.series} series.</b></p>
            <div class="plan">
              {#each plan.shelves as s}<div><span class="muted">{s.from}</span><span class="mono break">{s.there}{s.here && s.here !== s.there ? ` → ${s.here}` : ''}</span><span class="chip" class:ok={s.here} class:warn={!s.here && s.titles}>{s.here ? 'found' : s.titles ? 'not found' : 'empty'}</span></div>{/each}
            </div>
            {#each lost as s}<label class="field">Where is {s.from}'s {s.there} for Spool?<input class="input mono" bind:value={folders[s.there]} placeholder="/media/Movies" /></label>{/each}
          {/if}
          {@render trouble('bring')}
          <div><button class="btn primary" disabled={!!busy || bringing?.running || !((from.radarr.url && from.radarr.key) || (from.sonarr.url && from.sonarr.key))}>{bringing?.running ? 'Bringing it over…' : busy === 'bring' ? 'Asking…' : plan && !lost.length ? 'Bring it over' : 'Look'}</button></div>
        {/if}
      </form>
    {/if}
  </div>
</section>

<style>
  .begin {
    display: grid;
    gap: 10px;
    max-width: 780px;
  }
  h2 {
    margin: 0 0 4px;
    font: 600 24px/1.2 var(--serif);
  }
  .begin > div:first-child {
    margin-bottom: 8px;
  }
  .found {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    padding: 14px 16px;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 13px;
    width: 100%;
    padding: 14px 16px;
    background: none;
    border: 0;
    text-align: left;
    color: var(--text);
  }
  .top b {
    display: block;
    font-weight: 600;
  }
  .line {
    display: block;
    color: var(--muted);
    font-size: 13.5px;
    overflow-wrap: anywhere;
  }
  .tick {
    width: 22px;
    height: 22px;
    flex: none;
    border: 1.5px solid var(--line);
    border-radius: 50%;
    display: grid;
    place-items: center;
    font-size: 12px;
    font-weight: 700;
  }
  .tick.done {
    border-color: transparent;
    background: color-mix(in srgb, var(--ok) 18%, transparent);
    color: var(--ok);
  }
  .turn {
    color: var(--faint);
    font-size: 20px;
    transition: transform 0.15s;
  }
  .turn.on {
    transform: rotate(90deg);
  }
  .body {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 13px;
    padding: 2px 16px 17px 51px;
  }
  .body p {
    margin: 0;
  }
  .body a {
    color: var(--accent);
    font-weight: 550;
  }
  .cols {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 12px;
    align-items: start;
  }
  .picks {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }
  .picks .on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .plan {
    display: grid;
    gap: 6px;
    font-size: 13.5px;
  }
  .plan div {
    display: grid;
    grid-template-columns: 90px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: center;
  }
  .pictures {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: 10px;
  }
  .pictures button {
    display: grid;
    gap: 3px;
    align-content: start;
    padding: 12px 13px;
    text-align: left;
    color: var(--text);
    background: none;
    border: 1px solid var(--line);
    border-radius: 9px;
  }
  .pictures .on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .wrong {
    color: var(--bad);
    font-size: 14px;
    overflow-wrap: anywhere;
  }
  @media (max-width: 760px) {
    .body {
      padding-left: 16px;
    }
  }
</style>
