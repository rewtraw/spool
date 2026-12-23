<script lang="ts">
  import { api, type Decision, type Episode, type MediaFile, type Title, type Watched } from '../lib/api';
  import { app, act, go, loadTitles, markWatched, toast, deleted } from '../lib/state.svelte';
  import { age, ago, bytes, duration, fullDate, pct, qualityName, STATE_LABEL } from '../lib/format';
  import Subtitles from '../components/Subtitles.svelte';
  import Poster from '../components/Poster.svelte';
  import ClipMaker from '../components/ClipMaker.svelte';
  import JobLine from '../components/JobLine.svelte';
  import { canShareFiles, deliver, fetchFile, safeName, shareLink } from '../lib/save';

  let { id }: { id: number } = $props();

  type Detail = Title & { episodes: Episode[]; files: MediaFile[]; decisions: Decision[]; history: any[]; acquisitions: any[]; saved: any[]; plex?: { rating_key: string; url: string | null; section: string }; play?: { port: number; path?: string; files?: Record<string, string> }; watched?: Watched; watched_episodes?: Record<string, Watched>; local?: { extras: any[]; art: any[]; themes: string[]; notes: any } };
  let t = $state<Detail | null>(null);
  let missing = $state(false);
  let searching = $state('');
  let searchMessage = $state('');
  let showRejected = $state(false);
  let openSeasons = $state<Record<number, boolean>>({});
  let confirmDelete = $state(false);
  // The clip maker, opened on an episode or a video from its row.
  let clipping = $state<HTMLElement | null>(null);
  let clipOpen = $state(false);
  let clipEpisode = $state(0);
  function clipFrom(e: Episode) {
    clipEpisode = e.id;
    clipOpen = true;
    requestAnimationFrame(() => clipping?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
  }
  let deleteFiles = $state(false);
  let recycleDays = $state(7);
  api.get('/recycle').then((r) => (recycleDays = r.days)).catch(() => {});

  async function load() {
    try {
      // Someone who only watches is not sent how a title was got.
      const got = await api.get<Detail>(`/titles/${id}`);
      const d: Detail = { ...got, decisions: got.decisions ?? [], history: got.history ?? [], acquisitions: got.acquisitions ?? [], saved: got.saved ?? [] };
      const first = !t;
      t = d;
      if (first && d.kind === 'series') {
        const seasons = [...new Set(d.episodes.map((e) => e.season))].filter((s) => s > 0);
        const latest = Math.max(...seasons, 1);
        openSeasons = { [latest]: true };
      }
    } catch (e: any) {
      if (e.status === 404) missing = true;
    }
  }

  $effect(() => {
    app.titleTick[id];
    load();
  });

  const active = $derived(t?.acquisitions.filter((a) => ['downloading', 'importing', 'import_blocked'].includes(a.state)) ?? []);
  // What is on its way for each episode, in a word or two.
  const coming = $derived.by(() => {
    const map = new Map<number, string>();
    for (const a of active) {
      const job = a.job_id ? app.jobs[a.job_id] : null;
      const label =
        a.state === 'importing' ? 'Importing'
        : a.state === 'import_blocked' ? 'Needs attention'
        : !job || job.state === 'queued' ? 'Queued'
        : job.state === 'downloading' ? `Downloading ${Math.round(pct(job.done_bytes, job.total_bytes))}%`
        : job.state === 'paused' ? (job.message === 'Waiting for free space' ? 'Waiting for space' : 'Paused')
        : ['verifying', 'repairing', 'extracting', 'finishing'].includes(job.state) ? 'Unpacking'
        : 'Queued';
      for (const id of a.episode_ids ?? []) map.set(id, label);
    }
    return map;
  });
  const seasons = $derived.by(() => {
    if (!t) return [];
    const map = new Map<number, Episode[]>();
    for (const e of t.episodes) (map.get(e.season) ?? map.set(e.season, []).get(e.season)!).push(e);
    return [...map.entries()].sort((a, b) => (b[0] || -1) - (a[0] || -1));
  });
  const fileById = $derived(new Map((t?.files ?? []).map((f) => [f.id, f])));
  const accepted = $derived(t?.decisions.filter((d) => d.accepted) ?? []);
  const rejected = $derived(t?.decisions.filter((d) => !d.accepted) ?? []);
  const paused = $derived(!!app.status?.paused);
  const ceiling = $derived((app.profiles.find((p) => p.id === t?.profile_id)?.target_size_gb?.[1] ?? 0) * 1024 ** 3);
  // Files above the profile's size target, and by how much: what a smaller copy could save.
  const oversize = $derived.by(() => {
    const over = ceiling ? (t?.files ?? []).filter((f) => f.size > ceiling) : [];
    return { count: over.length, bytes: over.reduce((n, f) => n + f.size - ceiling, 0) };
  });
  const today = new Date().toISOString().slice(0, 10);
  const aired = (e: Episode) => !!e.air_date && e.air_date <= today;

  const SAVED_FROM: Record<string, string> = { grabbed: 'Downloaded before', runner_up: 'Kept as a fallback', manual: 'Added by hand' };
  async function grabSaved(n: any, anotherVersion = false) {
    await act(() => api.post(`/archive/${n.id}/grab`, { another_version: anotherVersion }), anotherVersion ? 'Sent to download. It will be kept beside the file you have.' : 'Download started');
    load();
  }
  async function checkSaved(n: any) {
    const r = await act(() => api.post<any>(`/archive/${n.id}/check`));
    if (r) {
      n.available = r.available;
      n.checked_at = r.checked_at;
    }
  }
  async function removeSaved(n: any) {
    await act(() => api.del(`/archive/${n.id}`));
    load();
  }

  async function patch(body: any) {
    await act(() => api.patch(`/titles/${id}`, body));
    load();
    loadTitles();
  }

  async function search(scope: { season?: number; episode?: number; smaller?: boolean } = {}, grab = true, key = 'all') {
    searching = key;
    searchMessage = '';
    const r = await act(() => api.post(`/titles/${id}/search`, { ...scope, grab }));
    searching = '';
    if (r) {
      searchMessage = r.message;
      await load();
      document.getElementById('releases')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }

  // ---- compact versions: a smaller copy made here and kept beside the original
  const compactOf = (fileId: number) => (t?.files ?? []).find((f) => f.compact_of === fileId);
  const compactCount = $derived((t?.files ?? []).filter((f) => f.compact_of).length);
  const compacting = $derived((t?.files ?? []).some((f) => f.compacting));
  let making = $state<any>(null);
  // Infuse is on Apple devices only. A title the film source knows is opened in Infuse's own
  // library, which plays it from Spool's door signed in as its person, so what is watched and
  // where they stopped come back here. One it does not know is handed over by its address,
  // at whatever name this app was reached by, and is played on its own.
  const apple = /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent);
  const infuseAt = (path?: string) => (apple && t?.play && path ? `infuse://x-callback-url/play?url=${encodeURIComponent(`${location.origin}${path}`)}` : '');
  const infuse = $derived(apple && t?.play && t.tmdb_id ? `infuse://movie/${t.tmdb_id}?play` : infuseAt(t?.play?.path));
  const infuseEpisode = (e: Episode, f: MediaFile) => (apple && t?.play?.files?.[f.id] && t.tmdb_id ? `infuse://series/${t.tmdb_id}-${e.season}-${e.episode}?play` : infuseAt(t?.play?.files?.[f.id]));
  // An encode sends no events as it goes, so the page asks while one of this title's is in line.
  $effect(() => {
    if (!compacting) {
      making = null;
      return;
    }
    const look = async () => {
      making = ((await api.get<any>('/activity').catch(() => null))?.compact?.now ?? []).find((n: any) => n.title_id === id) ?? null;
      if (!making) load();
    };
    look();
    const timer = setInterval(look, 3000);
    return () => clearInterval(timer);
  });
  async function makeCompact(f?: MediaFile) {
    const r = await act(() => api.post<any>('/compact', f ? { file_ids: [f.id] } : { title_ids: [id] }));
    if (r) toast(r.queued ? `${r.queued === 1 ? 'A compact version is' : `${r.queued} compact versions are`} in line. Progress is in Activity.${r.refused?.length ? ` ${r.refused.length} left out: ${r.refused[0].why}.` : ''}` : `None to make: ${r.refused?.[0]?.why ?? 'nothing would gain from one'}.`);
    load();
  }
  async function cancelCompact(f?: MediaFile) {
    const ids = f ? [f.id] : (t?.files ?? []).filter((x) => x.compacting).map((x) => x.id);
    await act(() => api.post('/compact/cancel', { file_ids: ids }), 'Cancelled');
    load();
  }
  async function keepCompact(f: MediaFile) {
    const from = fileById.get(f.compact_of ?? 0);
    if (!confirm(`Keep only the compact version of ${t?.title}?\n\nThe original${from ? ` (${bytes(from.size)})` : ''} is deleted${recycleDays > 0 ? ` and kept ${recycleDays} days in the recycle folder` : ' for good'}, and this ${bytes(f.size)} copy becomes the film.`)) return;
    await act(() => api.post(`/files/${f.id}/keep-compact`), 'The compact version is now the film');
    load();
  }

  let openSubs = $state<Record<number, boolean>>({});
  async function setExtra(f: any, extra: boolean) {
    await act(() => api.patch(`/files/${f.id}`, { extra }));
  }
  async function grab(d: Decision, anotherVersion = false) {
    await act(() => api.post(`/decisions/${d.id}/grab`, { another_version: anotherVersion }), anotherVersion ? 'Sent to download. It will be kept beside the file you have.' : 'Sent to download');
    load();
  }

  const inCollection = $derived(app.collections.find((c) => c.members.some((m) => m.title_id === id)));
  const myRole = $derived(inCollection?.members.find((m) => m.title_id === id)?.role ?? '');

  // Why Spool will not search or download for this title now, when it will not: said in
  // place of the buttons, so that nothing is offered that cannot work.
  const locked = $derived(
    !t ? ''
      : t.moving ? 'It is being moved to another location; searching is back when the move is done.'
      : t.offline ? `It is kept on ${t.location ?? 'a location'} that cannot be reached right now, so Spool is leaving it alone.`
      : t.read_only ? `It is kept on ${t.location}, which Spool only reads, so Spool does not search, download or upgrade for it.`
      : '',
  );

  // The other places this title could be moved to: those Spool may write to, that are there.
  let places = $state<any[]>([]);
  api.get<any[]>('/locations').then((p) => (places = p)).catch(() => {});
  const elsewhere = $derived(places.filter((p) => p.manage && p.online && p.name !== t?.location && (t?.kind === 'movie' ? p.movie_root : p.series_root)));
  async function cancelMove() {
    const waiting = t?.move_waiting;
    if (!waiting && !confirm(`Cancel the move of ${t?.title}? What has been copied so far is removed, and it stays where it is.`)) return;
    await act(() => api.post('/titles/move/cancel', { ids: [id] }), waiting ? 'Taken out of the line. It stays where it is.' : 'Stopping the move');
    load();
  }
  async function moveTo(where: string) {
    const place = places.find((p) => String(p.id) === where);
    if (!place || !t) return;
    const leaves = t.read_only ? ` ${t.location} is only read, so the original stays there as a copy.` : ' The original is removed once the copy has been checked.';
    if (!confirm(`Move ${t.title} to ${place.name}?${leaves}`)) return;
    await act(() => api.post('/titles/move', { ids: [id], location: place.id }), `Moving ${t.title} to ${place.name}`);
    load();
  }
  // While a move is under way, look again every few seconds for how far it has got.
  $effect(() => {
    if (!t?.moving) return;
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  });

  /** Put this title in a collection, a new one, none, or back where its sources have it. */
  async function place(where: string) {
    if (!where) return;
    let collection: number | null = where === 'auto' ? null : Number(where);
    if (where === 'new') {
      const name = prompt('Name the collection')?.trim();
      if (!name) return;
      const made = await act(() => api.post<{ id: number }>('/collections', { name }));
      if (!made) return;
      collection = made.id;
    }
    await act(() => api.put(`/titles/${id}/collection`, { collection }), 'Collection changed');
    loadTitles(true);
  }

  /** A film that is posted in episodes becomes the series it is listed as. */
  async function toSeries() {
    let made: any;
    const ok = await act(async () => { made = await api.post(`/titles/${id}/to-series`); }, 'Now a series. Looking for its episodes.');
    if (ok && made) {
      await loadTitles();
      go(`title/${made.id}`);
    }
  }

  async function remove() {
    const ok = await act(() => api.del<any>(`/titles/${id}?delete_files=${deleteFiles}`));
    if (ok) {
      deleted(`Removed ${ok.deleted}`, ok);
      await loadTitles();
      go('library');
    }
  }

  async function follow(on: boolean) {
    await act(() => api.post(`/channels/${id}/follow`, { follow: on }), on ? 'Following. New videos are fetched as they are posted.' : 'No longer following');
    load();
  }

  /** A private channel, or video, is kept from players, the activity and its history, and shown here only under Hidden. */
  async function makePrivate(on: boolean) {
    await act(() => api.post(`/channels/${id}/private`, { private: on }), on ? 'Private. Kept out of Infuse, the activity and history; in the library under Channels → Hidden.' : 'No longer private');
    load();
  }

  async function videoPrivate(e: Episode, on: boolean) {
    await act(() => api.post(`/episodes/${e.id}/private`, { private: on }), on ? `“${e.title}” is private` : `“${e.title}” is no longer private`);
    load();
  }

  async function toggleSeason(n: number, monitored: boolean) {
    await act(() => api.patch(`/titles/${id}/seasons/${n}`, { monitored }));
    load();
  }
  async function toggleEpisode(e: Episode) {
    await act(() => api.patch(`/episodes/${e.id}`, { monitored: !e.monitored }));
    load();
  }
  async function deleteFile(f: MediaFile) {
    if (f.compact_of) {
      if (!confirm(`Delete this compact version? The original is not touched, and another can be made.\n\n${f.rel_path}`)) return;
      await act(() => api.del(`/files/${f.id}`), 'Compact version deleted');
      return load();
    }
    const keep = recycleDays > 0;
    if (!confirm(`${keep ? `Delete this file? It is kept for ${recycleDays} days before it is removed for good.` : 'Permanently delete this file?'}\n\n${f.rel_path}`)) return;
    const r = await act(() => api.del<any>(`/files/${f.id}`));
    if (r) deleted('File deleted', r, load);
    load();
  }

  let fileInput = $state<HTMLInputElement>();
  async function upload() {
    const f = fileInput?.files?.[0];
    if (!f) return;
    await act(() => api.upload(`/titles/${id}/nzb?name=${encodeURIComponent(f.name)}`, f), 'Added to the queue');
    fileInput!.value = '';
    load();
  }

  const seasonOf = (n: number) => t?.seasons.find((s) => s.number === n)?.monitored ?? true;
  // A video being fetched to save, and one fetched that the share sheet would not take yet.
  let savingVideo = $state<Record<number, boolean>>({});
  let readyVideo = $state<Record<number, File>>({});

  /** Save a channel's video to this device, made into an MP4 that Photos takes. */
  async function saveVideo(e: Episode, f: MediaFile) {
    const url = `/api/files/${f.id}/mp4`;
    if (!canShareFiles()) {
      location.href = `${url}?download`;
      return;
    }
    savingVideo[f.id] = true;
    try {
      const file = readyVideo[f.id] ?? (await fetchFile(url, `${safeName(e.title, `Video ${e.id}`)}.mp4`, 'video/mp4'));
      if (await deliver(file)) delete readyVideo[f.id];
      else readyVideo[f.id] = file;
    } catch (err: any) {
      toast(err.message, 'error');
    } finally {
      delete savingVideo[f.id];
    }
  }

  // A channel's videos shared on the internet, by file, and the address they are shared at.
  let shared = $state<{ shares: any[]; address: string }>({ shares: [], address: '' });
  $effect(() => {
    if (t?.channel) api.get<typeof shared>('/shares').then((r) => (shared = r), () => {});
  });
  const shareOf = (f: MediaFile) => shared.shares.find((s) => s.file_id === f.id);

  /** Give a video a link that plays it for anyone on the internet, and hand the link over once
   * it is ready; one still being got ready says so. */
  async function shareVideo(f: MediaFile) {
    const s = shareOf(f) ?? (await act(() => api.post<any>('/shares', { file_id: f.id })));
    if (!s) return;
    shared = await api.get<typeof shared>('/shares').catch(() => shared);
    if (s.state === 'ready' && s.url) await shareLink(s.url, s.name);
    else toast('Getting it ready to share. Its link will be under Shared in a minute or two.');
  }

  const media = (f: MediaFile) => [f.media_info?.dynamic_range_type, f.media_info?.video_codec, f.media_info ? `${f.media_info.audio_codec} ${f.media_info.audio_channels || ''}`.trim() : '', f.release_group].filter(Boolean).join(' · ');

  // What lies in the folder beside the film or the episodes.
  const EXTRA: Record<string, string> = { trailer: 'Trailers', behind_the_scenes: 'Behind the scenes', deleted_scene: 'Deleted scenes', featurette: 'Featurettes', interview: 'Interviews', scene: 'Scenes', short: 'Shorts', clip: 'Clips', other: 'Other extras', sample: 'Samples', theme_video: 'Theme videos' };
  const ART: Record<string, string> = { poster: 'poster', backdrop: 'backdrop', banner: 'banner', logo: 'logo', thumb: 'thumbnail', clear_art: 'clear art', disc: 'disc art', square: 'square art' };
  const extraGroups = $derived.by(() => {
    const groups: { kind: string; items: any[] }[] = [];
    for (const e of t?.local?.extras ?? []) {
      const g = groups.find((x) => x.kind === e.kind);
      if (g) g.items.push(e);
      else groups.push({ kind: e.kind, items: [e] });
    }
    return groups.sort((a, b) => Object.keys(EXTRA).indexOf(a.kind) - Object.keys(EXTRA).indexOf(b.kind));
  });
  const artSummary = $derived.by(() => {
    const own: Record<string, number> = {};
    let seasons = 0;
    let frames = 0;
    for (const a of t?.local?.art ?? []) {
      if (a.of) frames++;
      else if (a.season != null) seasons++;
      else own[a.kind] = (own[a.kind] ?? 0) + 1;
    }
    const parts = Object.entries(own).map(([k, n]) => (n > 1 ? `${n} ${ART[k] ?? k}s` : `a ${ART[k] ?? k}`));
    if (seasons) parts.push(`${seasons} season ${seasons === 1 ? 'picture' : 'pictures'}`);
    if (frames) parts.push(`${frames} episode ${frames === 1 ? 'frame' : 'frames'}`);
    return parts;
  });
  const hasLocal = $derived(!!t?.local && (t.local.extras.length || t.local.art.length || t.local.themes.length || t.local.notes.rel_path));

  // ---- what the person signed in has watched
  const seenOf = (e: Episode): Watched | undefined => t?.watched_episodes?.[e.id];
  // A series' episodes there are to watch, and how many of them are watched.
  const toWatch = $derived((t?.episodes ?? []).filter((e) => e.season > 0 && e.file_id && t?.watched_episodes?.[e.id]));
  const seenCount = $derived(toWatch.filter((e) => seenOf(e)?.done).length);
  const seasonSeen = (eps: Episode[]) => {
    const held = eps.filter((e) => e.file_id && seenOf(e));
    return held.length > 0 && held.every((e) => seenOf(e)?.done);
  };
</script>

{#if missing}
  <div class="card empty">This title is not in the library. <a href="#/library" style="color:var(--accent)">Back to the library</a></div>
{:else if !t}
  <div class="empty">Loading…</div>
{:else}
  <div class="hero" style={t.fanart ? `--art:url("${t.fanart}")` : ''}>
    <div class="art"><Poster src={t.poster} title={t.title} kind={t.kind} /></div>
    <div class="info">
      <div class="heading">
        <a class="back" href="#/library">Library</a>
        <h1>{t.title}</h1>
        <div class="meta muted">
          {[t.year || '', t.kind === 'movie' ? (t.runtime ? `${t.runtime} min` : '') : t.network, t.kind === 'series' ? (t.status === 'ended' ? 'Ended' : t.status === 'continuing' ? 'Continuing' : '') : t.studio, t.genres.slice(0, 3).join(', '), t.original_language && t.original_language !== 'english' ? `In ${t.original_language[0].toUpperCase()}${t.original_language.slice(1)}` : ''].filter(Boolean).join(' · ')}
        </div>
      </div>
      <div class="details">
        {#if t.overview}<p class="overview">{t.overview}</p>{/if}
        {#if t.offline}<p class="where warn">Kept on {t.location ?? 'a location'} that cannot be reached right now. Spool leaves it alone until the location is back.</p>
        {:else if t.read_only}<p class="where">Kept on {t.location}, which Spool only reads: it can be played, and nothing here is downloaded, replaced or deleted.</p>
        {:else if t.location}<p class="where">Kept on {t.location}.</p>{/if}
        {#if app.manages && t.moving}
          <p class="where warn">{#if t.move?.total}Being moved to {t.move.to}: {bytes(t.move.done)} of {bytes(t.move.total)}.{:else}Waiting to be moved.{/if} It stays playable where it is until the move is done.
            <button class="btn small" onclick={cancelMove}>Cancel the move</button></p>
        {:else if app.manages && elsewhere.length && t.path && !t.offline}
          <p class="where">
            <select class="pick" aria-label="Move to another location" value={''} onchange={(e) => { moveTo(e.currentTarget.value); e.currentTarget.value = ''; }}>
              <option value="">Move to…</option>
              {#each elsewhere as p}<option value={p.id}>{p.name}{p.free != null ? ` (${bytes(p.free)} free)` : ''}</option>{/each}
            </select>
          </p>
        {/if}
        <p class="where">
          {#if inCollection}Part of <a class="link" href="#/collection/{inCollection.id}">{inCollection.name}</a>{#if myRole}, as {myRole === 'Alternative telling' ? 'an alternative telling' : `a ${myRole.toLowerCase()}`}{/if}.{/if}
          {#if app.manages}<select class="pick" aria-label="Collection" value={''} onchange={(e) => { place(e.currentTarget.value); e.currentTarget.value = ''; }}>
            <option value="">{inCollection ? 'Move…' : 'Put in a collection…'}</option>
            {#each app.collections.filter((c) => c.id !== inCollection?.id) as c}<option value={c.id}>{c.name}</option>{/each}
            <option value="new">A new collection…</option>
            {#if inCollection}<option value="0">None</option>{/if}
            <option value="auto">Where its sources put it</option>
          </select>{/if}
        </p>
        {#if app.manages && t.kind === 'movie' && t.in_episodes && !t.files.length}
          <div class="notice warn episodes">
            {#if t.as_series}
              <span>This is listed as a film here and as a series of {t.as_series.episodes} episodes elsewhere, and it is posted as the episodes. Spool turns single episodes down for a film, so as a film it may never arrive.</span>
              <button class="btn small" onclick={toSeries}>Switch to series</button>
            {:else}
              <span>This film is posted in episodes, and Spool turns single episodes down for a film. No series of the same name was found; if there is one, add it from Discover and remove this film.</span>
            {/if}
          </div>
        {/if}
        {#if app.manages && locked}
          <div class="notice lockednote">
            <b>No searching here.</b> {locked}
            {#if t.read_only && !t.offline && !t.moving}To get a different copy of it, use <b>Move to…</b> above to put it on a location Spool manages, or turn on "Let Spool change files here" for {t.location} under <a class="link" href="#/settings/storage">Settings</a>.{/if}
          </div>
        {/if}
        {#if (t.kind === 'movie' && (t.tmdb_id || t.imdb_id)) || t.plex?.url || infuse}
          <div class="links">
            {#if infuse}<a href={infuse} title="Plays the film in Infuse on this device.">Play in Infuse <span aria-hidden="true">↗</span></a>{/if}
            {#if t.plex?.url}<a href={t.plex.url} target="_blank" rel="noopener noreferrer">Open in Plex <span aria-hidden="true">↗</span></a>{/if}
            {#if t.kind === 'movie' && (t.tmdb_id || t.imdb_id)}<a href={t.tmdb_id ? `https://letterboxd.com/tmdb/${t.tmdb_id}` : `https://letterboxd.com/imdb/${t.imdb_id}`} target="_blank" rel="noopener noreferrer">Letterboxd <span aria-hidden="true">↗</span></a>{/if}
          </div>
        {/if}
        {#if app.me && t.watched}
          {@const w = t.watched}
          <div class="watch">
            {#if t.kind === 'movie'}
              {#if w.done}<span class="chip ok">✓ Watched</span>
              {:else if w.position}<span class="muted">Stopped at {duration(w.position)}{w.runtime ? ` of ${duration(w.runtime)}` : ''}</span>
              {:else}<span class="muted">Not watched</span>{/if}
              <button class="btn small" onclick={() => markWatched(t!.id, !w.done)}>{w.done ? 'Mark not watched' : 'Mark watched'}</button>
              {#if !w.done && w.position && w.runtime}<div class="progress" role="progressbar" aria-label="How far through" aria-valuenow={Math.round(pct(w.position, w.runtime))} aria-valuemin="0" aria-valuemax="100"><i style="width:{pct(w.position, w.runtime)}%"></i></div>{/if}
            {:else if toWatch.length}
              {#if w.done}<span class="chip ok">✓ Watched</span>{:else}<span class="muted">{seenCount} of {toWatch.length} {toWatch.length === 1 ? 'episode' : 'episodes'} watched</span>{/if}
              <button class="btn small" onclick={() => markWatched(t!.id, !w.done)}>{w.done ? 'Mark none watched' : 'Mark all watched'}</button>
              {#if !w.done && seenCount}<div class="progress" role="progressbar" aria-label="Episodes watched" aria-valuenow={Math.round(pct(seenCount, toWatch.length))} aria-valuemin="0" aria-valuemax="100"><i style="width:{pct(seenCount, toWatch.length)}%"></i></div>{/if}
            {/if}
          </div>
        {/if}
        {#if !t.offline && (t.kind === 'movie' ? t.files.some((f) => !f.compact_of) : t.episodes.some((e) => e.file_id))}
          <div class="clipping" bind:this={clipping}><ClipMaker titleId={t.id} kind={t.kind} channel={!!t.channel} bind:open={clipOpen} bind:episodeId={clipEpisode} episodes={t.episodes} watched={t.watched_episodes ?? {}} filmPosition={t.kind === 'movie' && t.watched && !t.watched.done ? (t.watched.position ?? 0) : 0} /></div>
        {/if}
        {#if app.manages && t.channel}
        <!-- A channel: its videos come from its site, so there is nothing to search for or monitor. -->
        <div class="controls">
          <label class="check"><input type="checkbox" checked={t.channel.follow} onchange={(e) => follow(e.currentTarget.checked)} /> Follow: fetch what it posts</label>
          <label class="check" title="Kept out of Infuse and other players, the activity and its history, and shown in the library only under Channels → Hidden"><input type="checkbox" checked={!!t.channel.private} onchange={(e) => makePrivate(e.currentTarget.checked)} /> Private, with every video in it</label>
          {#if t.channel.url}<a class="btn small ghost" href={t.channel.url} target="_blank" rel="noreferrer">Open on {t.network ?? 'its site'}</a>{/if}
        </div>
        <div class="row wrap">
          {#if t.files.length}
            {#if compacting}<button class="btn ghost" onclick={() => cancelCompact()}>Cancel compact versions</button>
            {:else}<button class="btn ghost" title="Make a smaller copy of each video that would gain from one, kept beside it for playing away from home" onclick={() => makeCompact()}>Make compact versions</button>{/if}
          {/if}
          <button class="btn ghost" onclick={async () => { const r = await act(() => api.post(`/titles/${id}/scan`)); if (r) { searchMessage = `Scan: ${r.files_found} files on disk, ${r.files_added} added, ${r.files_missing} missing`; load(); } }}>Rescan folder</button>
          <button class="btn ghost danger" onclick={() => (confirmDelete = true)}>Remove</button>
        </div>
        {#if t.channel.follow}<p class="faint small">Looked at every hour{t.channel.checked_at ? `, last ${ago(t.channel.checked_at)}` : ''}. New videos are fetched as they appear.</p>{/if}
        {#if searchMessage}<p class="muted" role="status">{searchMessage}</p>{/if}
        {:else if app.manages}
        <div class="controls">
          <label class="check"><input type="checkbox" checked={t.monitored} onchange={(e) => patch({ monitored: e.currentTarget.checked })} /> Monitored</label>
          <label class="check" title="Nobody and nothing can delete its files or replace them, upgrades and assistants included, until this is taken off"><input type="checkbox" checked={t.protected} onchange={(e) => patch({ protected: e.currentTarget.checked })} /> Protected</label>
          <select class="input auto" value={t.profile_id} onchange={(e) => patch({ profile_id: Number(e.currentTarget.value) })} aria-label="Quality profile">
            {#each app.profiles.filter((p) => p.kind === (t!.kind === 'movie' ? 'movie' : 'tv')) as p}<option value={p.id}>{p.name}</option>{/each}
            {#if !app.profiles.some((p) => p.id === t!.profile_id)}<option value={t.profile_id}>No profile</option>{/if}
          </select>
          {#if t.kind === 'movie'}
            <select class="input auto" value={t.minimum_availability} onchange={(e) => patch({ minimum_availability: e.currentTarget.value })} aria-label="Get it once it is">
              <option value="announced">Get as soon as announced</option>
              <option value="in_cinemas">Get once in cinemas</option>
              <option value="released">Get once released for home</option>
            </select>
          {/if}
        </div>
        <div class="row wrap">
          {#if !locked}
          <button class="btn primary" disabled={!!searching} onclick={() => search({}, true, 'all')}>
            {searching === 'all' ? 'Searching…' : t.kind === 'movie' ? 'Search and download' : 'Get missing episodes'}
          </button>
          <button class="btn" disabled={!!searching} onclick={() => search({}, false, 'look')}>{searching === 'look' ? 'Searching…' : 'Show releases'}</button>
          {#if oversize.count}<button class="btn" disabled={!!searching} title="Replace {oversize.count === 1 ? 'the file' : `${oversize.count} files`} over this profile's size target with a smaller copy, even at lower quality" onclick={() => search({ smaller: true }, true, 'smaller')}>{searching === 'smaller' ? 'Searching…' : `Find a smaller copy (${bytes(oversize.bytes)} over target)`}</button>{/if}
          {/if}
          {#if t.kind === 'series' && t.files.length}
            {#if compacting}<button class="btn ghost" onclick={() => cancelCompact()}>Cancel compact versions</button>
            {:else}<button class="btn ghost" title="Make a smaller copy of each episode that would gain from one, kept beside it for playing away from home" onclick={() => makeCompact()}>Make compact versions</button>{/if}
          {/if}
          <button class="btn ghost" onclick={async () => { await act(() => api.post(`/titles/${id}/refresh`), 'Details refreshed'); load(); }}>Refresh details</button>
          <button class="btn ghost" onclick={async () => { const r = await act(() => api.post(`/titles/${id}/scan`)); if (r) { searchMessage = `Scan: ${r.files_found} files on disk, ${r.files_added} added, ${r.files_missing} missing`; load(); } }}>Rescan folder</button>
          <button class="btn ghost danger" onclick={() => (confirmDelete = true)}>Remove</button>
        </div>
        {#if paused}<p class="faint small">Spool is paused: a download asked for here waits in line until it is set going.</p>{/if}
        {#if searchMessage}<p class="muted" role="status">{searchMessage}</p>{/if}
        {/if}
      </div>
    </div>
  </div>

  {#if active.length}
    <section>
      <div class="section-title">In progress</div>
      <div class="stack">
        {#each active as a (a.id)}
          <div class="card pad">
            <div class="row wrap"><span class="chip {a.state === 'import_blocked' ? 'warn' : 'accent'}">{a.state === 'downloading' ? STATE_LABEL[app.jobs[a.job_id]?.state ?? 'queued'] : STATE_LABEL[a.state]}</span><span class="chip">{qualityName(a.quality, t.kind)}</span><span class="mono faint break grow">{a.release.title}</span></div>
            <div style="margin-top:9px"><JobLine job={app.jobs[a.job_id]} state={a.state} error={a.error} size={a.release.size} /></div>
            <div class="row wrap" style="margin-top:10px">
              {#if a.state === 'import_blocked'}<button class="btn small" onclick={async () => { await act(() => api.post(`/activity/${a.id}/import_anyway`)); load(); }}>Import anyway</button>{/if}
              <button class="btn small" onclick={async () => { await act(() => api.post(`/activity/${a.id}/cancel_blocklist`), 'Removed. Looking for another release.'); load(); }}>Remove and find another</button>
              <button class="btn small ghost danger" onclick={async () => { await act(() => api.post(`/activity/${a.id}/cancel`), 'Removed'); load(); }}>Remove</button>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  {#if t.kind === 'movie'}
    {#if app.manages}
    <section>
      <div class="section-title">{t.files.length > 1 ? 'Versions' : 'File'}</div>
      {#if t.files.length}
        {#each t.files as f (f.id)}
          <div class="card pad file">
            <div class="grow">
              <div class="row wrap"><span class="chip ok">{qualityName(f.quality, 'movie')}</span>{#if f.edition}<span class="chip">{f.edition}</span>{/if}{#if f.compact_of}<span class="chip accent">Compact version</span>{#if f.base}<span class="chip">On {f.copy_on?.name ?? 'another location'}</span>{/if}{:else if f.base}<span class="chip">Copy on {f.copy_on?.name ?? 'another location'}</span>{:else if t.files.length > 1}<span class="chip {f.extra ? '' : 'accent'}">{f.extra ? 'Extra version' : 'Main'}</span>{/if}<span class="muted">{bytes(f.size)}</span><span class="muted">{media(f)}</span></div>
              <div class="mono faint break" style="margin-top:6px">{f.base ?? t.path}/{f.rel_path}</div>
              {#if f.compact_of}
                {@const from = fileById.get(f.compact_of)}
                <p class="faint small" style="margin:6px 0 0">A smaller copy Spool made{from ? ` of the ${bytes(from.size)} file above, at ${Math.round((f.size / from.size) * 100)}% of its size` : ''}. Players are offered it as a version; searches and upgrades go on treating the original as the film.</p>
              {:else if f.base}<p class="faint small" style="margin:6px 0 0">A copy kept on {f.copy_on?.name ?? 'another location'}{f.copy_on && !f.copy_on.online ? ', which cannot be reached right now' : ''}. Spool plays it and changes nothing there.</p>
              {:else}<Subtitles fileId={f.id} />{/if}
              {#if !f.compact_of && !compactOf(f.id)}
                {#if f.compacting}
                  <p class="where warn" style="margin:8px 0 0">{#if making?.file_id === f.id && making.total_ms}Making a compact version: {Math.round(pct(making.done_ms, making.total_ms))}%{making.speed ? `, at ${making.speed.toFixed(1)}× the speed it plays` : ''}.{:else}Waiting for a compact version to be made.{/if} <button class="btn small" onclick={() => cancelCompact(f)}>Cancel</button></p>
                {:else if f.compact?.can}
                  <p class="faint small" style="margin:8px 0 0"><button class="btn small" onclick={() => makeCompact(f)}>Make a compact version</button> About {bytes(f.compact.bytes ?? 0)}, kept beside this file for playing away from home.</p>
                {:else if f.compact?.why}
                  <p class="faint small" style="margin:8px 0 0">No compact version: {f.compact.why}.</p>
                {/if}
              {/if}
            </div>
            {#if f.compact_of}
              {#if !f.base && fileById.get(f.compact_of) && !fileById.get(f.compact_of)?.base}<button class="btn small ghost" title="Delete the original and keep this smaller copy as the film, to make room" onclick={() => keepCompact(f)}>Keep only this</button>{/if}
              <button class="btn small ghost danger" onclick={() => deleteFile(f)}>Delete</button>
            {:else if !f.base}
            {#if t.files.filter((x) => !x.compact_of).length > 1}<button class="btn small ghost" title={f.extra ? 'Upgrades and smaller copies will replace this file' : 'Keep this file whatever else is downloaded; upgrades replace only the main file'} onclick={() => setExtra(f, !f.extra)}>{f.extra ? 'Make main' : 'Keep as extra'}</button>{/if}
            <button class="btn small ghost danger" onclick={() => deleteFile(f)}>Delete</button>
            {/if}
          </div>
        {/each}
        {#if t.files.length > 1}<p class="faint small" style="margin-top:8px">Upgrades and smaller copies replace the main file. Extra versions stay until you delete them. To add one, use "Keep both" on a release below.</p>{/if}
      {:else}
        <div class="card empty">
          {#if !t.available}Not released yet{#if t.digital_release || t.physical_release || t.in_cinemas}. {t.digital_release ? `Digital release ${fullDate(t.digital_release)}` : t.physical_release ? `Physical release ${fullDate(t.physical_release)}` : `In cinemas ${fullDate(t.in_cinemas)}`}{/if}.
          {:else if t.monitored}No file yet. Spool is watching the indexer feeds for an acceptable release.
          {:else}No file, and not monitored.{/if}
        </div>
      {/if}
    </section>
    {/if}
  {:else}
    <section>
      <div class="section-title">{t.channel ? 'Videos' : 'Episodes'}</div>
      <div class="stack">
        {#each seasons as [n, eps] (n)}
          {@const have = eps.filter((e) => e.file_id).length}
          {@const airedCount = eps.filter(aired).length}
          <div class="card season">
            <div class="shead">
              <button class="toggle" onclick={() => (openSeasons[n] = !openSeasons[n])} aria-expanded={!!openSeasons[n]}>
                <span class="caret" class:open={openSeasons[n]}>›</span>
                <b>{t.channel ? n : n === 0 ? 'Specials' : `Season ${n}`}</b>
                <span class="chip {have >= airedCount && airedCount > 0 ? 'ok' : have < airedCount && seasonOf(n) ? 'warn' : ''}">{have} / {airedCount}{airedCount < eps.length ? ` of ${eps.length}` : ''}</span>
              </button>
              {#if app.me && have}{@const all = seasonSeen(eps)}<button class="btn small ghost" onclick={() => markWatched(t!.id, !all, { season: n })} title={all ? 'Mark every episode of this season not watched' : 'Mark every episode of this season watched'}>{all ? 'Season watched ✓' : 'Mark season watched'}</button>{/if}
              {#if app.manages && !t.channel}
              <label class="check small"><input type="checkbox" checked={seasonOf(n)} onchange={(e) => toggleSeason(n, e.currentTarget.checked)} /> Monitored</label>
              {#if n > 0 && !locked}<button class="btn small" disabled={!!searching} onclick={() => search({ season: n }, true, `s${n}`)}>{searching === `s${n}` ? 'Searching…' : 'Search season'}</button>{:else if n > 0 && locked}<span class="faint small" title={locked}>No searching: {t.moving ? 'being moved' : t.offline ? `${t.location ?? 'its location'} is away` : `${t.location} is only read`}</span>{/if}
              {/if}
            </div>
            {#if openSeasons[n]}
              <div class="eps">
                {#each eps.filter((e) => app.manages || e.file_id) as e (e.id)}
                  {@const f = e.file_id ? fileById.get(e.file_id) : null}
                  {@const ew = seenOf(e)}
                  <div class="ep" class:dim={!e.monitored && !f}>
                    {#if app.manages && !t.channel}<input type="checkbox" checked={e.monitored} onchange={() => toggleEpisode(e)} aria-label="Monitor episode {e.episode}" />{/if}
                    {#if !t.channel}<span class="num">{e.episode}</span>{/if}
                    <div class="grow">
                      <div class="truncate">{e.title || 'To be announced'}</div>
                      <div class="faint small">{e.air_date ? fullDate(e.air_date) : 'No air date'}{f && app.manages ? ` · ${bytes(f.size)}${f.release_group ? ' · ' + f.release_group : ''}` : ''}{ew && !ew.done && ew.position ? ` · stopped at ${duration(ew.position)}` : ''}</div>
                      {#if ew && !ew.done && ew.position && ew.runtime}<div class="progress ep-part" aria-hidden="true"><i style="width:{pct(ew.position, ew.runtime)}%"></i></div>{/if}
                    </div>
                    {#if app.me && f && ew}<button class="seen-toggle" class:on={ew.done} aria-pressed={ew.done} aria-label="{ew.done ? 'Watched. Mark' : 'Mark'} episode {e.episode} {ew.done ? 'not watched' : 'watched'}" title={ew.done ? 'Watched. Tap to mark not watched' : 'Mark watched'} onclick={() => markWatched(t!.id, !ew.done, { episode_id: e.id })}>✓</button>{/if}
                    {#if f && app.manages}<span class="chip ok">{qualityName(f.quality, 'series')}</span>{/if}
                    {#if app.manages && f && compactOf(f.id)}<span class="chip" title="A compact version of {bytes(compactOf(f.id)?.size ?? 0)} is kept beside it">Compact</span>
                    {:else if app.manages && f?.compacting}<span class="chip accent" title="A compact version is being made or waiting to be">{making?.file_id === f.id && making.total_ms ? `Compact ${Math.round(pct(making.done_ms, making.total_ms))}%` : 'Compact soon'}</span>{/if}
                    {#if app.manages && coming.get(e.id)}<span class="chip accent">{coming.get(e.id)}</span>
                    {:else if !f && !aired(e)}<span class="chip">Not aired</span>
                    {:else if !f && t.channel}<span class="chip">Not here</span>
                    {:else if !f && e.monitored}<span class="chip warn">Missing</span>
                    {:else if !f}<span class="chip">Not here</span>{/if}
                    {#if app.manages && !f && aired(e) && locked}<span class="faint small" title={locked}>{t.moving ? 'being moved' : t.offline ? `${t.location ?? 'its location'} is away` : `no searching on ${t.location}`}</span>{/if}
                    {#if app.manages && t.channel && e.video && (t.channel.private || e.video.private)}<span class="chip" title="Kept out of Infuse and other players, the activity and its history">Private</span>{/if}
                    {#if f && infuseEpisode(e, f) && !t.channel?.private && !e.video?.private}<a class="btn small ghost" href={infuseEpisode(e, f)} title="Plays the episode in Infuse on this device." aria-label="Play episode {e.episode} in Infuse">Play</a>{/if}
                    {#if app.manages && aired(e) && !locked && !t.channel}<button class="btn small ghost" disabled={!!searching} onclick={() => search({ episode: e.id }, true, `e${e.id}`)} aria-label="Search for episode {e.episode}">{searching === `e${e.id}` ? '…' : 'Search'}</button>{/if}
                    {#if f && t.channel}<button class="btn small ghost" class:primary={!!readyVideo[f.id]} disabled={!!savingVideo[f.id]} title="Saves the video to this device: on a phone, Save Video in the share sheet puts it in Photos" onclick={() => saveVideo(e, f)}>{savingVideo[f.id] ? 'Fetching…' : readyVideo[f.id] ? 'Save it now' : 'Save'}</button>{/if}
                    {#if f && t.channel && shared.address}<button class="btn small ghost" title="A link that plays it for anyone on the internet, at {shared.address}" onclick={() => shareVideo(f)}>{shareOf(f)?.state === 'making' ? 'Sharing…' : shareOf(f) ? 'Shared link' : 'Share'}</button>{/if}
                    {#if f && !t.offline}<button class="btn small ghost" title="Cut a clip from it, chosen by what is said" onclick={() => clipFrom(e)}>Clip</button>{/if}
                    {#if app.manages && t.channel && e.video && !t.channel.private}<button class="btn small ghost" title={e.video.private ? 'Offer it to players again, and keep its history' : 'Keep it out of Infuse and other players, the activity and its history'} onclick={() => videoPrivate(e, !e.video?.private)}>{e.video.private ? 'Unhide' : 'Hide'}</button>{/if}
                    {#if e.video?.url}<a class="btn small ghost" href={e.video.url} target="_blank" rel="noreferrer" title="The video on {t.network ?? 'its site'}">Source</a>{/if}
                    {#if f && app.manages}<button class="btn small ghost" aria-expanded={!!openSubs[e.id]} onclick={() => (openSubs[e.id] = !openSubs[e.id])}>Subtitles</button>{/if}
                    {#if f && app.manages}<button class="btn small ghost danger" onclick={() => deleteFile(f)}>Delete</button>{/if}
                  </div>
                  {#if f && openSubs[e.id]}<div class="epsubs"><Subtitles fileId={f.id} /></div>{/if}
                {/each}
              </div>
            {/if}
          </div>
        {/each}
        {#if !seasons.length}<div class="card empty">No episodes are known for this series yet.</div>{/if}
      </div>
    </section>
  {/if}

  {#if app.manages && hasLocal && t.local}
    {@const L = t.local}
    <section>
      <div class="section-title">Also in the folder</div>
      <div class="card pad local">
        <p class="muted">Found beside the {t.kind === 'movie' ? 'film' : 'episodes'}, under the names Plex, Jellyfin, Emby and Kodi use. Spool leaves these where they are: an upgrade replaces only the {t.kind === 'movie' ? 'film' : 'episode'} itself.</p>
        {#each extraGroups as g}
          <div class="group">
            <div class="label">{EXTRA[g.kind] ?? g.kind} <span class="faint">{g.items.length}</span></div>
            {#each g.items as e}
              <div class="row line"><span class="grow truncate">{e.name || 'Trailer'}</span><span class="faint small mono truncate path">{e.rel_path}</span><span class="faint small">{bytes(e.size)}</span></div>
            {/each}
          </div>
        {/each}
        {#if artSummary.length}
          <div class="group">
            <div class="label">Artwork</div>
            <div class="line">{artSummary.join(', ')}.{#if L.art.some((a: any) => (a.kind === 'poster' || a.kind === 'backdrop') && a.season == null && !a.of)} The folder's own poster and backdrop are shown in place of the ones from {t.kind === 'series' && t.tvmaze_id ? 'TVmaze' : 'TMDB'}.{/if}</div>
          </div>
        {/if}
        {#if L.themes.length}
          <div class="group"><div class="label">Theme music</div><div class="line mono small">{L.themes.join(', ')}</div></div>
        {/if}
        {#if L.notes.rel_path}
          <div class="group">
            <div class="label">A media server's notes</div>
            <div class="line"><span class="mono small">{L.notes.rel_path}</span>{#if L.notes.tmdb_id || L.notes.imdb_id || L.notes.tvdb_id} names it as {[L.notes.tmdb_id ? `TMDB ${L.notes.tmdb_id}` : '', L.notes.imdb_id ? `IMDb ${L.notes.imdb_id}` : '', L.notes.tvdb_id ? `TVDB ${L.notes.tvdb_id}` : ''].filter(Boolean).join(', ')}.{:else} names no id.{/if}</div>
          </div>
        {/if}
      </div>
    </section>
  {/if}

  {#if app.manages}
  <section id="releases">
    <div class="row wrap">
      <div class="section-title grow">Releases considered</div>
      <label class="btn small ghost upload">Add an NZB<input type="file" accept=".nzb" bind:this={fileInput} onchange={upload} hidden /></label>
    </div>
    {#if !t.decisions.length}
      <div class="card empty">No releases have been looked at yet. They appear here as Spool sees them in the feeds, or when you search.</div>
    {:else}
      <div class="card scroll-x">
        <table class="table">
          <thead><tr><th>Release</th><th>Quality</th><th>Size</th><th>Age</th><th>Verdict</th><th></th></tr></thead>
          <tbody>
            {#each [...accepted, ...(showRejected ? rejected : [])] as d (d.id)}
              <tr class:rej={!d.accepted}>
                <td><div class="mono break rel">{d.release.title}</div><div class="faint small">{d.release.indexer}{d.covers ? ` · ${d.covers}` : ''}{d.languages.length ? ` · ${d.languages.join(', ')}` : ''}</div></td>
                <td style="white-space:nowrap">{qualityName(d.quality, t.kind)}</td>
                <td class="muted" style="white-space:nowrap">{bytes(d.release.size)}</td>
                <td class="muted" style="white-space:nowrap">{age(d.release.published)}</td>
                <td class="verdict">
                  {#if d.accepted}<span class="chip ok">{d.id === accepted[0]?.id ? 'Best choice' : 'Acceptable'}</span>{#if ceiling && d.release.size > ceiling}<div class="faint small">Over the profile's size target; used only if nothing smaller fits.</div>{/if}
                  {:else}{#each d.rejections as r}<div class="reason">{r.message}</div>{/each}{/if}
                </td>
                <td><div class="row" style="gap:6px;flex-wrap:nowrap"><button class="btn small" onclick={() => grab(d)}>{d.accepted ? 'Download' : 'Download anyway'}</button>{#if t.kind === 'movie' && t.files.length}<button class="btn small ghost" title="Download this and keep it beside the file you already have, as another version of the film" onclick={() => grab(d, true)}>Keep both</button>{/if}</div></td>
              </tr>
            {/each}
          </tbody>
        </table>
        {#if !accepted.length && !showRejected}<div class="empty" style="padding:20px">None of the {rejected.length} releases seen is acceptable.</div>{/if}
      </div>
      {#if rejected.length}
        <button class="btn small ghost" onclick={() => (showRejected = !showRejected)}>{showRejected ? 'Hide' : 'Show'} {rejected.length} rejected, with reasons</button>
      {/if}
    {/if}
  </section>
  {/if}

  {#if t.saved?.length}
    <section id="saved">
      <div class="section-title">Saved releases</div>
      <div class="card scroll-x">
        <table class="table">
          <thead><tr><th>Release</th><th>Quality</th><th>Size</th><th>Saved</th><th>On Usenet</th><th></th></tr></thead>
          <tbody>
            {#each t.saved as n (n.id)}
              <tr>
                <td><div class="mono break rel">{n.release.title}</div><div class="faint small">{SAVED_FROM[n.source] ?? n.source}{n.covers ? ` · ${n.covers}` : ''}</div></td>
                <td style="white-space:nowrap">{qualityName(n.quality, t.kind)}</td>
                <td class="muted" style="white-space:nowrap">{bytes(n.release.size)}</td>
                <td class="muted" style="white-space:nowrap">{ago(n.fetched_at)}</td>
                <td style="white-space:nowrap">
                  {#if !n.available}<span class="faint">Not checked</span>
                  {:else if n.available[1] > 0 && n.available[0] * 100 >= n.available[1] * 90}<span class="chip ok">Available</span>
                  {:else}<span class="chip bad">Gone</span>{/if}
                  {#if n.checked_at}<div class="faint small">{ago(n.checked_at)}</div>{/if}
                </td>
                <td>
                  <div class="row saved-actions">
                    <button class="btn small" onclick={() => grabSaved(n)}>Download</button>{#if t.kind === 'movie' && t.files.length}<button class="btn small ghost" title="Download this and keep it beside the file you already have, as another version of the film" onclick={() => grabSaved(n, true)}>Keep both</button>{/if}
                    <button class="btn small ghost" onclick={() => checkSaved(n)}>Check</button>
                    <button class="btn small ghost" onclick={() => removeSaved(n)}>Remove</button>
                  </div>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
      <p class="faint small">Spool keeps the NZB of every release it downloads, and of the next-best options, so they can be fetched again later without an indexer.</p>
    </section>
  {/if}

  {#if t.history.length}
    <section>
      <div class="section-title">History</div>
      <div class="card scroll-x">
        <table class="table">
          <tbody>
            {#each t.history.slice(0, 40) as h (h.id)}
              <tr>
                <td style="white-space:nowrap"><span class="chip {h.tone}">{h.label}</span></td>
                <td><div class="mono faint break">{h.data.release ?? h.data.path ?? ''}</div>{#if h.data.reason}<div class="muted small">{h.data.reason}</div>{/if}</td>
                <td class="muted" style="white-space:nowrap">{ago(h.ts)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  {/if}

  {#if app.manages}<p class="faint mono path break">{t.path}</p>{/if}

  {#if confirmDelete}
    <div class="scrim" role="presentation" onclick={(e) => e.target === e.currentTarget && (confirmDelete = false)}>
      <div class="card dialog" role="dialog" aria-modal="true" aria-label="Remove {t.title}">
        <h2>Remove {t.title}?</h2>
        <p class="muted">Spool will forget this title and stop looking for it.</p>
        <label class="check"><input type="checkbox" bind:checked={deleteFiles} /> Also delete its {t.file_count} {t.file_count === 1 ? 'file' : 'files'}{recycleDays > 0 ? ` (kept ${recycleDays} days in the recycle folder, then removed)` : ' permanently'}</label>
        <div class="row" style="justify-content:flex-end">
          <button class="btn ghost" onclick={() => (confirmDelete = false)}>Cancel</button>
          <button class="btn danger" onclick={remove}>Remove</button>
        </div>
      </div>
    </div>
  {/if}
{/if}

<style>
  .saved-actions {
    gap: 6px;
    flex-wrap: nowrap;
  }
  .links {
    display: flex;
    gap: 16px;
    flex-wrap: wrap;
  }
  .hero {
    position: relative;
    display: grid;
    grid-template-columns: 190px minmax(0, 1fr);
    gap: 28px;
    padding: 26px;
    margin: -8px 0 6px;
    border-radius: 14px;
    overflow: hidden;
    border: 1px solid var(--line);
    background: var(--surface);
    isolation: isolate;
  }
  .hero::before {
    content: '';
    position: absolute;
    inset: 0;
    background-image: linear-gradient(90deg, var(--surface) 22%, color-mix(in srgb, var(--surface) 72%, transparent) 60%, color-mix(in srgb, var(--surface) 88%, transparent)), var(--art, none);
    background-size: cover;
    background-position: center 20%;
    z-index: -1;
  }
  .info, .heading, .details {
    display: grid;
    /* One column as wide as the space, not as wide as its widest control. */
    grid-template-columns: minmax(0, 1fr);
    gap: 12px;
    align-content: start;
    min-width: 0;
  }
  .back {
    color: var(--muted);
    font-size: 13px;
    font-weight: 550;
  }
  .back::before {
    content: '‹ ';
  }
  .meta {
    font-size: 14px;
  }
  .local {
    display: grid;
    gap: 14px;
  }
  .local p {
    margin: 0;
  }
  .local .label {
    font-weight: 600;
    font-size: 13.5px;
    margin-bottom: 4px;
  }
  .local .line {
    gap: 12px;
    padding: 3px 0;
    font-size: 14px;
  }
  .local .path {
    max-width: 46%;
  }
  .where {
    margin: 0;
    font-size: 13.5px;
    color: var(--faint);
  }
  .lockednote {
    margin-top: 10px;
    font-size: 14px;
  }
  .pick {
    font: inherit;
    font-size: 13px;
    color: var(--muted);
    background: transparent;
    border: 1px solid var(--line);
    border-radius: 7px;
    padding: 2px 6px;
    margin-left: 6px;
    max-width: 210px;
  }
  .episodes {
    display: flex;
    gap: 12px;
    align-items: center;
    flex-wrap: wrap;
    margin-top: 10px;
  }
  .episodes span {
    flex: 1 1 260px;
  }
  .where.warn {
    color: var(--warn);
  }
  .overview {
    max-width: 72ch;
    color: var(--muted);
    display: -webkit-box;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .links a {
    color: var(--accent);
    font-size: 14px;
    font-weight: 550;
  }
  @media (hover: hover) {
    .links a:hover {
      text-decoration: underline;
    }
  }
  .controls {
    display: flex;
    gap: 12px;
    flex-wrap: wrap;
    align-items: center;
  }
  .auto {
    width: auto;
  }
  section {
    margin-top: 30px;
    display: grid;
    gap: 12px;
  }
  .pad {
    padding: 14px 15px;
  }
  .file {
    display: flex;
    gap: 12px;
    align-items: flex-start;
  }
  .season {
    overflow: hidden;
  }
  .shead {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 12px 8px 6px;
    flex-wrap: wrap;
  }
  .toggle {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: 1;
    min-width: 160px;
    height: 36px;
    padding: 0 8px;
    background: none;
    border: none;
    cursor: pointer;
    text-align: left;
    border-radius: 6px;
  }
  .caret {
    display: inline-block;
    width: 12px;
    color: var(--faint);
    font-size: 18px;
    transition: transform 0.12s;
  }
  .caret.open {
    transform: rotate(90deg);
  }
  .eps {
    border-top: 1px solid var(--line);
  }
  .watch {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .watch .progress {
    flex: 1 0 100%;
    max-width: 420px;
  }
  /* An episode's tick: hollow until it is watched. */
  .clipping {
    margin: 4px 0 10px;
  }
  .seen-toggle {
    flex: none;
    width: 28px;
    height: 28px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    border: 1.5px solid var(--line);
    background: transparent;
    color: var(--faint);
    font-size: 13px;
    font-weight: 700;
  }
  .seen-toggle.on {
    border-color: var(--ok);
    background: var(--ok);
    color: #fff;
  }
  @media (hover: hover) {
    .seen-toggle:not(.on):hover {
      border-color: var(--ok);
      color: var(--ok);
    }
  }
  .ep-part {
    height: 3px;
    margin-top: 5px;
    max-width: 240px;
  }
  .ep {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 9px 14px;
    border-bottom: 1px solid var(--line);
  }
  .epsubs {
    padding: 0 14px 12px 52px;
    border-bottom: 1px solid var(--line);
  }
  .ep:last-child {
    border-bottom: none;
  }
  .ep.dim {
    opacity: 0.55;
  }
  .num {
    width: 24px;
    text-align: right;
    color: var(--faint);
    font-variant-numeric: tabular-nums;
  }
  .small {
    font-size: 12.5px;
  }
  .rel {
    min-width: 240px;
  }
  tr.rej td {
    color: var(--muted);
  }
  .verdict {
    min-width: 230px;
  }
  .reason {
    font-size: 13.5px;
    color: var(--text);
  }
  .reason + .reason {
    margin-top: 3px;
  }
  .upload {
    cursor: pointer;
  }
  .path {
    margin-top: 26px;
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
    width: min(440px, 100%);
    padding: 22px;
    display: grid;
    gap: 14px;
    box-shadow: var(--shadow);
  }
  @media (max-width: 760px) {
    .hero {
      grid-template-columns: 96px minmax(0, 1fr);
      gap: 14px;
      padding: 14px;
    }
    /* Only the heading shares the poster row; everything else gets the full card. */
    .info { display: contents; }
    .heading { grid-column: 2; }
    .details { grid-column: 1 / -1; }
    .controls .auto { min-width: 0; max-width: 100%; }
    .pick { margin-left: 0; max-width: 100%; }
    .hero h1 { overflow-wrap: anywhere; }

    .hero :global(.btn) {
      white-space: normal;
      height: auto;
      min-height: 36px;
      text-align: left;
    }
    .ep {
      flex-wrap: wrap;
      row-gap: 6px;
    }
    /* The episode's name keeps the first line to itself; what it has and can do goes beneath. */
    .ep .grow {
      flex: 1 1 calc(100% - 84px);
    }
  }
</style>
