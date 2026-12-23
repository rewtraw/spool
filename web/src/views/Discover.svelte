<script lang="ts">
  // One search across everything Spool can get: films and series (TMDB, TVmaze, AniList),
  // albums (MusicBrainz) and books (Open Library). "Everything" shows the best few of each,
  // and each kind can be looked at on its own.
  import { api, type Title } from '../lib/api';
  import { app, act, go, loadTitles, route, toast } from '../lib/state.svelte';
  import Poster from '../components/Poster.svelte';
  import VideoGet from '../components/VideoGet.svelte';
  import ListsFollow from '../components/ListsFollow.svelte';
  import { bytes } from '../lib/format';

  type Scope = 'all' | 'movie' | 'series' | 'music' | 'books' | 'videos' | 'lists';
  const SCOPES: [Scope, string][] = [['movie', 'Movies'], ['series', 'Series'], ['music', 'Music'], ['books', 'Books'], ['videos', 'Videos'], ['lists', 'Lists'], ['all', 'Everything']];
  const asked = route.query.get('kind') as Scope | null;
  let kind = $state<Scope>(asked && SCOPES.some(([k]) => k === asked) ? asked : 'movie');
  let query = $state(route.query.get('q') ?? '');
  // Videos and lists are got by their links, not searched for.
  const byLink = $derived(kind === 'videos' || kind === 'lists');
  let link = $state('');
  type Found = Title & { library_id?: number | null; anime?: { format: string; episodes: number; name: string; as_series?: boolean } };
  let found = $state<{ movies: Found[]; series: Found[]; movies_error?: string | null }>({ movies: [], series: [] });
  // Albums: an artist's own first, when what was typed is their name, then the rest. The two
  // are asked for side by side; albums by name come back first, and the artist's slot in above.
  let named = $state<any[]>([]);
  let artist = $state<{ name: string; disambiguation: string } | null>(null);
  let own = $state<any[]>([]);
  const ownAlbums = $derived(own.length);
  const albums = $derived([...own, ...named.filter((r) => !own.some((o) => o.group.mbid === r.group.mbid))]);
  // MusicBrainz answers one request a second, so a search overtaken by the next is given up.
  let musicAsk: AbortController | null = null;
  let books = $state<any[]>([]);
  // Whether this Spool has anywhere to get an EPUB from; audiobooks come from the indexers.
  let epubs = $state(false);
  api.get<{ status: any }>('/books').then((r) => (epubs = !!r.status?.epubs)).catch(() => {});
  let partErrors = $state<{ music?: string; books?: string }>({});
  // The kind asked for first, then what the other kind has under the same name.
  const results = $derived(kind === 'movie' ? found.movies : kind === 'series' ? found.series : []);
  const others = $derived(kind === 'movie' ? found.series : kind === 'series' ? found.movies : []);
  const video = $derived(kind === 'all' || kind === 'movie' || kind === 'series');
  /** How many of each "Everything" shows before "See all". */
  const FEW = 6;
  const FORMAT: Record<string, string> = { TV: 'series', TV_SHORT: 'short series', MOVIE: 'film', OVA: 'OVA', ONA: 'web series', SPECIAL: 'special' };
  let searching = $state(false);
  let searched = $state(false);
  let error = $state('');
  let adding = $state<Title | null>(null);
  let profileId = $state(0);
  let monitored = $state(true);
  let searchNow = $state(true);
  let saving = $state(false);
  // Where the new title is kept, when there is more than one place that can take it.
  let places = $state<any[]>([]);
  let placeId = $state(0);
  api.get<any[]>('/locations').then((p) => (places = p)).catch(() => {});
  const choices = $derived(places.filter((p) => p.manage && p.online && (addingKind === 'movie' ? p.movie_root : p.series_root)));

  const addingKind = $derived(adding?.kind ?? kind);
  const profiles = $derived(app.profiles.filter((p) => p.kind === (addingKind === 'movie' ? 'movie' : 'tv')));

  let timer: ReturnType<typeof setTimeout>;
  let seq = 0;
  function onInput() {
    clearTimeout(timer);
    timer = setTimeout(run, 350);
  }

  // What each part was last searched for, so changing scope asks only for what is new.
  let did: Record<string, string> = {};

  async function run() {
    const q = query.trim();
    // A link pasted where a title is searched for: a Letterboxd list to follow, or a video to get.
    if (/^https?:\/\//i.test(q) && !/imdb\.com\//i.test(q)) {
      link = q;
      query = '';
      kind = /letterboxd\.com\//i.test(q) ? 'lists' : 'videos';
      return;
    }
    if (byLink) return;
    const mine = ++seq;
    if (!q) {
      found = { movies: [], series: [] };
      musicAsk?.abort();
      named = [];
      own = [];
      artist = null;
      books = [];
      did = {};
      searched = false;
      error = '';
      return;
    }
    searching = true;
    error = '';
    const want = (part: string) => did[part] !== q && (kind === 'all' || part === (kind === 'movie' || kind === 'series' ? 'video' : kind));
    const parts: Promise<void>[] = [];
    if (want('video'))
      parts.push(
        api.get<typeof found>(`/lookup/all?q=${encodeURIComponent(q)}`).then(
          (r) => { if (mine === seq) { found = r; did.video = q; } },
          (e) => { if (mine === seq) { error = e.message; found = { movies: [], series: [] }; } },
        ),
      );
    // Album and book searches need two letters or more.
    if (want('music') && q.length > 1) {
      musicAsk?.abort();
      const ask = (musicAsk = new AbortController());
      const enc = encodeURIComponent(q);
      own = [];
      artist = null;
      parts.push(
        api.get<any[]>(`/music/find?q=${enc}`, ask.signal).then(
          (r) => { if (mine === seq) { named = r; did.music = q; partErrors.music = ''; } },
          (e) => { if (mine === seq && !ask.signal.aborted) { named = []; partErrors.music = e.message; } },
        ),
      );
      // Not waited for: the page shows what it has, and the artist's albums when they come.
      api.get<{ artist: any; albums: any[] }>(`/music/find/artist?q=${enc}`, ask.signal).then(
        (r) => { if (mine === seq) { artist = r.artist; own = r.albums; } },
        () => {},
      );
    }
    if (want('books') && q.length > 1)
      parts.push(
        api.get<any[]>(`/books/lookup?q=${encodeURIComponent(q)}`).then(
          (r) => { if (mine === seq) { books = r; did.books = q; partErrors.books = ''; } },
          (e) => { if (mine === seq) { books = []; partErrors.books = e.message; } },
        ),
      );
    await Promise.all(parts);
    if (mine === seq) {
      searched = true;
      searching = false;
    }
  }
  // Opened with a search already in the address (#/discover?q=…).
  if (route.query.get('q')) run();

  function scope(k: Scope) {
    kind = k;
    if (query.trim()) run();
  }

  async function wantAlbum(r: any) {
    try {
      const w = await api.post<any>('/music/wants', { mbid: r.group.mbid });
      r.want_id = w.want.id;
      r.state = w.want.state;
      toast(w.want.state === 'have' ? `${r.group.title} is already in the music folder` : `Wanted ${r.group.title}. Spool looks for it now.`);
    } catch (e: any) {
      toast(e.message);
    }
  }

  /** Want a book as an EPUB, an audiobook or both; a book already added gains the other. */
  async function addBook(w: any, formats: string[]) {
    const b = await act(() => api.post<any>('/books', { ol_work: w.ol_work, formats }), formats.includes('audiobook') && formats.includes('epub') ? `Wanted ${w.title}, the EPUB and the audiobook` : formats.includes('audiobook') ? `Wanted the audiobook of ${w.title}` : `Added ${w.title}`);
    if (b) {
      w.book_id = b.id;
      w.formats = [...(b.epub ? ['epub'] : []), ...(b.audio ? ['audiobook'] : [])];
    }
  }

  /** A file a module lists, pasted by its MD5, wanted as a book of its own: for one Open
   *  Library has no work for, such as a volume of a set it catalogues as one. */
  const md5 = $derived(epubs && /^[0-9a-f]{32}$/i.test(query.trim()) ? query.trim().toLowerCase() : '');
  async function addFile() {
    const b = await act(() => api.post<any>('/books', { md5 }), 'Added the file');
    if (b) go(`book/${b.id}`);
  }

  const WANT_LABEL: Record<string, string> = { wanted: 'Wanted', downloading: 'Downloading', have: 'Here' };
  const nothing = $derived(!found.movies.length && !found.series.length && !albums.length && !books.length);

  function open(t: Title) {
    adding = t;
    const of = app.profiles.filter((p) => p.kind === (t.kind === 'movie' ? 'movie' : 'tv'));
    const preferred = t.kind === 'movie' ? app.status?.default_movie_profile : app.status?.default_series_profile;
    profileId = of.find((p) => p.id === preferred)?.id ?? of[0]?.id ?? 0;
    monitored = true;
    searchNow = true;
    placeId = places.find((p) => p.new_titles)?.id ?? 0;
    usualProfile();
  }

  /** The profile a new title gets on the place chosen: that place's own, or the usual one. */
  function usualProfile() {
    if (!adding) return;
    const of = app.profiles.filter((p) => p.kind === (adding!.kind === 'movie' ? 'movie' : 'tv'));
    const here = places.find((p) => p.id === placeId);
    const own = adding.kind === 'movie' ? here?.movie_profile : here?.series_profile;
    const usual = adding.kind === 'movie' ? app.status?.default_movie_profile : app.status?.default_series_profile;
    profileId = of.find((p) => p.id === own)?.id ?? of.find((p) => p.id === usual)?.id ?? of[0]?.id ?? 0;
  }

  async function add() {
    if (!adding) return;
    saving = true;
    const t = await act(() => api.post<Title>('/titles', { kind: adding!.kind, tmdb_id: adding!.tmdb_id, tvmaze_id: adding!.tvmaze_id, profile_id: profileId, monitored, search: searchNow && monitored, location: choices.length > 1 ? placeId : undefined }), `Added ${adding.title}`);
    saving = false;
    if (t) {
      // Stay on the results, to add more of them: this one now says it is in the library.
      (adding as Found).library_id = t.id;
      adding = null;
      await loadTitles();
    }
  }
</script>

<header class="head"><h1>Discover</h1></header>

<div class="bar">
  <div class="seg" role="tablist" aria-label="What to find">
    {#each SCOPES as [k, label]}
      <button role="tab" aria-selected={kind === k} class:on={kind === k} onclick={() => scope(k)}>{label}</button>
    {/each}
  </div>
  {#if !byLink}<input class="input grow" type="search" placeholder={kind === 'music' ? 'An artist, an album, or both' : kind === 'books' ? 'A title, an author, or both' : kind === 'all' ? 'A film, series, album or book' : 'Search by title, or paste an IMDb id'} bind:value={query} oninput={onInput} onkeydown={(e) => e.key === 'Enter' && run()} data-search />{/if}
</div>

{#snippet card(r: Found)}
  <div class="card result">
    <div class="art"><Poster src={r.poster} title={r.title} kind={r.kind} /></div>
    <div class="grow body">
      <div class="row wrap"><h2>{r.title}</h2><span class="muted">{r.year || ''}</span></div>
      <div class="faint meta">{[r.network ?? r.studio, r.status === 'ended' ? 'Ended' : r.status === 'continuing' ? 'Continuing' : '', r.runtime ? `${r.runtime} min` : '', r.genres.slice(0, 3).join(', '), r.anime ? `Anime ${FORMAT[r.anime.format] ?? ''}${r.anime.episodes > 1 ? `, ${r.anime.episodes} episodes` : ''}` : ''].filter(Boolean).join(' · ')}</div>
      {#if r.anime?.as_series}<p class="hint-line">Listed here as a film, and posted as its {r.anime.episodes} episodes. Add it from the series below to collect them.</p>{/if}
      <p class="overview">{r.overview}</p>
      <div class="row">
        {#if r.library_id}
          <a class="btn small" href="#/title/{r.library_id}">In library</a>
        {:else}
          <button class="btn small" class:primary={!r.anime?.as_series} onclick={() => open(r)}>Add</button>
        {/if}
      </div>
    </div>
  </div>
{/snippet}

{#snippet album(r: any)}
  <div class="card result">
    <div class="art"><img class="square" src={r.cover} alt="" loading="lazy" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')} /></div>
    <div class="grow body">
      <div class="row wrap"><h2>{r.group.title}</h2><span class="muted">{r.group.year || ''}</span></div>
      <div class="muted">{r.group.artist}</div>
      <div class="faint meta">{r.group.kind}</div>
      <div class="row">
        {#if r.have}<a class="btn small" href="#/library?kind=music">In library</a>
        {:else if r.want_id}<a class="btn small" href="#/wanted/{r.want_id}">{WANT_LABEL[r.state] ?? 'Wanted'}</a>
        {:else}<button class="btn small primary" onclick={() => wantAlbum(r)}>Want</button>{/if}
      </div>
    </div>
  </div>
{/snippet}

{#snippet book(w: any)}
  <div class="card result">
    <div class="art"><Poster src={w.cover} title={w.title} kind="book" /></div>
    <div class="grow body">
      <div class="row wrap"><h2>{w.title}</h2><span class="muted">{w.year || ''}</span></div>
      <div class="muted">{(w.authors ?? []).join(', ')}</div>
      {#if w.subtitle || w.editions}<div class="faint meta">{[w.subtitle, w.editions ? `${w.editions} editions` : ''].filter(Boolean).join(' · ')}</div>{/if}
      <div class="row">
        {@render bookActs(w)}
      </div>
    </div>
  </div>
{/snippet}

<!-- "Everything" shows a few of each kind, small, to choose from or to see more of. -->
{#snippet mini(cover: string | null | undefined, square: boolean, name: string, line: string, action: import('svelte').Snippet)}
  <div class="card mini">
    <div class="thumb" class:cd={square}>{#if cover}<img src={cover} alt="" loading="lazy" onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')} />{/if}</div>
    <div class="grow body">
      <b class="clamp">{name}</b>
      <span class="faint small clamp">{line}</span>
      <div>{@render action()}</div>
    </div>
  </div>
{/snippet}

{#snippet bookActs(w: any)}
  {@const has = w.formats ?? []}
  <span class="acts">
    {#if has.includes('epub')}<a class="btn small" href="#/book/{w.book_id}">EPUB wanted</a>{:else if w.on_shelf}<span class="chip ok" title="Already on Florilegium's shelf">On your shelf</span>{:else if epubs}<button class="btn small primary" onclick={() => addBook(w, ['epub'])}>EPUB</button>{/if}
    {#if has.includes('audiobook')}<a class="btn small" href="#/book/{w.book_id}">Audiobook wanted</a>{:else}<button class="btn small" class:primary={!has.length && !w.on_shelf && !epubs} onclick={() => addBook(w, ['audiobook'])}>Audiobook</button>{/if}
  </span>
{/snippet}

{#snippet more(k: Scope, n: number, label: string)}
  {#if n > FEW}<button class="btn small ghost more" onclick={() => scope(k)}>See all {n} {label}</button>{/if}
{/snippet}

{#if kind === 'videos'}
  {#key link}<VideoGet initial={link} />{/key}
{:else if kind === 'lists'}
  {#key link}<ListsFollow initial={link} />{/key}
{:else}
{#if error && video}
  <div class="card empty">{error}{#if error.includes('TMDB')} <a class="link" href="#/settings/connections">Open Settings</a>{/if}</div>
{/if}
{#if searching && nothing}
  <div class="empty">Searching…</div>
{:else if !searched}
  <div class="card empty">Find a film, a series, an album or a book. Films and series are added to the library; albums and books are wanted, and Spool fetches them.</div>
{:else if kind === 'all'}
  {#if nothing}<div class="card empty">Nothing found for “{query.trim()}”.</div>{/if}
  {#each [['movie', 'Films', found.movies], ['series', 'Series', found.series]] as [k, label, list]}
    {#if (list as Found[]).length}
      <div class="section-title">{label}</div>
      <div class="minis">
        {#each (list as Found[]).slice(0, FEW) as r (`${r.tmdb_id}:${r.tvmaze_id}`)}
          {#snippet act()}{#if r.library_id}<a class="btn small" href="#/title/{r.library_id}">In library</a>{:else}<button class="btn small" class:primary={!r.anime?.as_series} onclick={() => open(r)}>Add</button>{/if}{/snippet}
          {@render mini(r.poster, false, r.title, [r.year || '', r.network ?? r.studio, r.anime ? 'Anime' : ''].filter(Boolean).join(' · '), act)}
        {/each}
      </div>
      {@render more(k as Scope, (list as Found[]).length, (label as string).toLowerCase())}
    {/if}
  {/each}
  {#if albums.length}
    <div class="section-title">{artist && ownAlbums ? `Albums by ${artist.name}` : 'Albums'}</div>
    <div class="minis">
      {#each albums.slice(0, FEW) as r (r.group.mbid)}
        {#snippet act()}{#if r.have}<a class="btn small" href="#/library?kind=music">In library</a>{:else if r.want_id}<a class="btn small" href="#/wanted/{r.want_id}">{WANT_LABEL[r.state] ?? 'Wanted'}</a>{:else}<button class="btn small primary" onclick={() => wantAlbum(r)}>Want</button>{/if}{/snippet}
        {@render mini(r.cover, true, r.group.title, [r.group.artist, r.group.year || '', r.group.kind].filter(Boolean).join(' · '), act)}
      {/each}
    </div>
    {@render more('music', albums.length, 'albums')}
  {:else if partErrors.music}<p class="faint small">Albums could not be searched: {partErrors.music}</p>{/if}
  {#if books.length}
    <div class="section-title">Books</div>
    <div class="minis">
      {#each books.slice(0, FEW) as w (w.ol_work)}
        {#snippet act()}{@render bookActs(w)}{/snippet}
        {@render mini(w.cover, false, w.title, [(w.authors ?? []).join(', '), w.year || ''].filter(Boolean).join(' · '), act)}
      {/each}
    </div>
    {@render more('books', books.length, 'books')}
  {:else if partErrors.books}<p class="faint small">Books could not be searched: {partErrors.books}</p>{/if}
{:else if kind === 'music'}
  {#if partErrors.music}<div class="card empty">{partErrors.music}</div>
  {:else if !albums.length}<div class="card empty">MusicBrainz has no album for “{query.trim()}”.</div>
  {:else}
    <p class="faint source">Albums, from MusicBrainz. Spool looks for a FLAC copy, or 320k when there is none, and files it in the music folder.</p>
    {#if artist && ownAlbums}
      <div class="artist">
        <h2>{artist.name}</h2>
        {#if artist.disambiguation}<span class="faint">{artist.disambiguation}</span>{/if}
        <span class="faint small">· {ownAlbums} albums and EPs, oldest first</span>
      </div>
      <div class="results">{#each albums.slice(0, ownAlbums) as r (r.group.mbid)}{@render album(r)}{/each}</div>
      {#if albums.length > ownAlbums}<div class="section-title">Other matches</div>{/if}
    {/if}
    <div class="results">{#each albums.slice(artist ? ownAlbums : 0) as r (r.group.mbid)}{@render album(r)}{/each}</div>
  {/if}
{:else if kind === 'books'}
  {#if md5}<div class="card empty">That is the MD5 of a file. <button class="btn small primary" onclick={addFile}>Add the file as a book</button> Spool fetches it as it is named where it is listed, for a book Open Library has no entry of its own for.</div>
  {:else if partErrors.books}<div class="card empty">{partErrors.books}</div>
  {:else if !books.length}<div class="card empty">Open Library has nothing for “{query.trim()}”.</div>
  {:else}
    <p class="faint source">Books, from Open Library. The audiobook comes from the indexers and goes to the audiobooks folder.{epubs ? ' The EPUB goes to Florilegium when that is set up.' : ''}</p>
    <div class="results">{#each books as w (w.ol_work)}{@render book(w)}{/each}</div>
  {/if}
{:else}
  {#if !results.length && !error}
    <div class="card empty">{kind === 'movie' && found.movies_error ? found.movies_error : `No ${kind === 'movie' ? 'movies' : 'series'} found for “${query.trim()}”.`}{#if kind === 'movie' && found.movies_error?.includes('TMDB')} <a class="link" href="#/settings/connections">Open Settings</a>{/if}</div>
  {/if}
  {#if results.length}<p class="faint source">{kind === 'movie' ? 'Films, from TMDB.' : 'Series, from TVmaze, and from TMDB where TVmaze has none.'} Anime is also looked up on AniList, under any of its names.</p>{/if}
  <div class="results">
    {#each results as r (`${r.tmdb_id}:${r.tvmaze_id}`)}{@render card(r)}{/each}
  </div>
  {#if others.length}
    <div class="section-title also">{kind === 'movie' ? 'Series' : 'Films'} with this name</div>
    <div class="results">
      {#each others.slice(0, 6) as r (`${r.tmdb_id}:${r.tvmaze_id}`)}{@render card(r)}{/each}
    </div>
  {/if}
{/if}
{/if}

{#if adding}
  <div class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (adding = null)} onkeydown={(e) => e.key === 'Escape' && (adding = null)}>
    <div class="card dialog" role="dialog" aria-modal="true" aria-label="Add {adding.title}">
      <h2>Add {adding.title} {adding.year ? `(${adding.year})` : ''}</h2>
      <label class="field">Quality profile
        <select class="input" bind:value={profileId}>
          {#each profiles as p}<option value={p.id}>{p.name}</option>{/each}
        </select>
      </label>
      {#if choices.length > 1}
        <label class="field">Keep it on
          <select class="input" bind:value={placeId} onchange={usualProfile}>
            {#each choices as p}<option value={p.id}>{p.name}{p.free != null ? ` (${bytes(p.free)} free)` : ''}</option>{/each}
          </select>
        </label>
      {/if}
      <label class="check"><input type="checkbox" bind:checked={monitored} /> Monitor, and get it when an acceptable release appears</label>
      <label class="check"><input type="checkbox" bind:checked={searchNow} disabled={!monitored} /> Search for it right away</label>
      {#if app.status?.paused}<p class="faint small">Spool is paused: what it finds waits in line until it is set going.</p>{/if}
      {#if !profiles.length}<p class="faint small">There is no quality profile for {addingKind === 'movie' ? 'movies' : 'series'} yet. Create one in Settings first.</p>{/if}
      <div class="row end">
        <button class="btn ghost" onclick={() => (adding = null)}>Cancel</button>
        <button class="btn primary" disabled={saving || !profiles.length} onclick={add}>{saving ? 'Adding…' : 'Add to library'}</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .also {
    margin: 34px 0 12px;
  }
  .hint-line {
    margin: 6px 0 0;
    color: var(--warn, var(--accent));
    font-size: 13.5px;
  }
  .head {
    margin-bottom: 18px;
  }
  .bar {
    display: flex;
    gap: 10px;
    margin-bottom: 20px;
    flex-wrap: wrap;
  }
  .bar .input {
    flex: 1 1 240px;
    width: auto;
  }
  .seg {
    display: inline-flex;
    padding: 3px;
    border-radius: 9px;
    background: var(--raised);
    border: 1px solid var(--line);
  }
  .seg {
    max-width: 100%;
    overflow-x: auto;
  }
  .seg button {
    height: 28px;
    padding: 0 12px;
    white-space: nowrap;
    border: none;
    background: transparent;
    border-radius: 6px;
    cursor: pointer;
    font-size: 13.5px;
    font-weight: 500;
    color: var(--muted);
  }
  .seg button.on {
    background: var(--surface);
    color: var(--text);
  }
  .source {
    font-size: 12.5px;
    margin-bottom: 10px;
  }
  .section-title {
    margin: 26px 0 12px;
  }
  .more {
    margin-top: 10px;
  }
  .acts {
    display: inline-flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .artist {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px 10px;
    margin: 6px 0 14px;
  }
  .artist h2 {
    margin: 0;
  }
  .minis {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, 280px), 1fr));
    gap: 10px;
  }
  .mini {
    display: flex;
    gap: 12px;
    padding: 10px;
    min-width: 0;
  }
  .mini .body {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .mini .body > div {
    margin-top: auto;
    padding-top: 4px;
  }
  .clamp {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .thumb {
    width: 54px;
    aspect-ratio: 2 / 3;
    flex: none;
    border-radius: 5px;
    overflow: hidden;
    background: var(--raised);
    align-self: flex-start;
  }
  .thumb.cd {
    aspect-ratio: 1;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .square {
    width: 100%;
    aspect-ratio: 1;
    object-fit: cover;
    border-radius: 6px;
    background: var(--raised);
    display: block;
  }
  .results {
    display: grid;
    gap: 12px;
  }
  .result {
    display: flex;
    gap: 16px;
    padding: 14px;
  }
  .art {
    width: 92px;
    flex: none;
  }
  .body {
    display: grid;
    gap: 6px;
    align-content: start;
  }
  .meta {
    font-size: 13px;
  }
  .overview {
    color: var(--muted);
    font-size: 14px;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .link {
    color: var(--accent);
    font-weight: 550;
  }
  .scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: grid;
    place-items: center;
    padding: 18px;
    z-index: 40;
  }
  .dialog {
    width: min(460px, 100%);
    padding: 22px;
    display: grid;
    gap: 16px;
    box-shadow: var(--shadow);
  }
  .end {
    justify-content: flex-end;
  }
  .small {
    font-size: 13px;
  }
  @media (max-width: 760px) {
    .art {
      width: 70px;
    }
  }
</style>
