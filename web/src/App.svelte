<script lang="ts">
  import { onMount } from 'svelte';
  import { app, boot, route, go, signOut } from './lib/state.svelte';
  import { api } from './lib/api';
  import Home from './views/Home.svelte';
  import Library from './views/Library.svelte';
  import TitleView from './views/Title.svelte';
  import Discover from './views/Discover.svelte';
  import Activity from './views/Activity.svelte';
  import Archive from './views/Archive.svelte';
  import Settings from './views/Settings.svelte';
  import CollectionView from './views/Collection.svelte';
  import Clips from './views/Clips.svelte';
  import Shared from './views/Shared.svelte';
  import Album from './views/Album.svelte';
  import BookView from './views/Book.svelte';
  import Wanted from './views/Wanted.svelte';
  import Health from './views/Health.svelte';
  import Player from './components/Player.svelte';

  const nav = [
    { id: 'home', label: 'Home', icon: 'M3 11.5 12 4l9 7.5V20a1 1 0 0 1-1 1h-5v-6H9v6H4a1 1 0 0 1-1-1z' },
    { id: 'library', label: 'Library', icon: 'M4 4h4v16H4zM10 4h4v16h-4zM16.5 5.2l3.8-1 3 14.6-3.8 1z' },
    { id: 'discover', label: 'Discover', icon: 'M11 4a7 7 0 1 0 4.4 12.5L20 21l1.4-1.4-4.6-4.6A7 7 0 0 0 11 4zm0 2a5 5 0 1 1 0 10 5 5 0 0 1 0-10z' },
    { id: 'clips', label: 'Clips', icon: 'M9.6 7.2A3.5 3.5 0 1 0 8 8.9L10.6 12 8 15.1a3.5 3.5 0 1 0 1.6 1.7L12 14l7.5 8H22L9.6 7.2zM6.5 8a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3zm0 11a1.5 1.5 0 1 1 0-3 1.5 1.5 0 0 1 0 3zM22 2h-2.5L13.4 9l1.3 1.5z' },
    { id: 'shared', label: 'Shared', icon: 'M18 16a3 3 0 0 0-2.4 1.2l-6.7-3.4a3 3 0 0 0 0-1.6l6.7-3.4A3 3 0 1 0 15 7l-6.7 3.4a3 3 0 1 0 0 3.2L15 17a3 3 0 1 0 3-1z' },
    { id: 'activity', label: 'Activity', icon: 'M12 3v10.6l-3.3-3.3-1.4 1.4L12 16.4l4.7-4.7-1.4-1.4L12 13.6zM5 19h14v2H5z' },
    { id: 'archive', label: 'Archive', icon: 'M3 4h18v5H3zm2 7h14v9H5zm4 2.5v2h6v-2z' },
    { id: 'settings', label: 'Settings', icon: 'M4 6h10v2H4zm12 0h4v2h-4zM4 11h4v2H4zm6 0h10v2H10zM4 16h10v2H4zm12 0h4v2h-4zM14 4.5h2v5h-2zM8 9.5h2v5H8zM14 14.5h2v5h-2z' },
  ];

  let name = $state('');
  let password = $state('');
  let loginError = $state('');

  onMount(boot);

  async function claim(e: Event) {
    e.preventDefault();
    loginError = '';
    try {
      await api.post('/claim', { name, password });
      password = '';
      await boot();
      go('home');
    } catch (err: any) {
      loginError = err.message;
    }
  }

  async function signIn(e: Event) {
    e.preventDefault();
    loginError = '';
    try {
      await api.post('/login', { name, password });
      password = '';
      await boot();
    } catch (err: any) {
      loginError = err.message;
    }
  }

  // Someone who only watches has the library, and a page to ask for more from.
  const shown = $derived(app.manages ? nav : nav.filter((n) => ['home', 'library', 'clips'].includes(n.id)));
  const askAt = $derived(app.manages ? '' : '/ask');

  // A title, a collection, an album or a book is somewhere in the library.
  const active = $derived(['title', 'collection', 'album', 'book', 'wanted'].includes(route.view) ? 'library' : route.view);
  const busy = $derived(Object.values(app.jobs).filter((j) => !['completed', 'failed', 'paused'].includes(j.state)).length);

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (t && ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName)) return;
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const map: Record<string, string> = { '1': 'home', '2': 'library', '3': 'discover', '4': 'activity', '5': 'archive', '6': 'settings' };
    if (map[e.key] && shown.some((n) => n.id === map[e.key])) go(map[e.key]);
    if (e.key === '/') {
      e.preventDefault();
      if (!['library', 'discover', 'archive'].includes(route.view) || !app.manages) go('library');
      setTimeout(() => (document.querySelector('[data-search]') as HTMLInputElement | null)?.focus(), 30);
    }
  }
</script>

<svelte:window onkeydown={onKey} />

{#if app.signedOut && app.unclaimed}
  <main class="signin">
    <form class="card" onsubmit={claim}>
      <div class="brand"><span class="mark"></span>Spool</div>
      <div>
        <h1>Welcome. Who runs this Spool?</h1>
        <p class="muted">A name and a password for you. Nobody else can change anything without them, and the players on your television sign in with the same ones.</p>
      </div>
      <label class="field">Name<input class="input" bind:value={name} autocomplete="username" autocapitalize="none" spellcheck="false" maxlength="40" required /></label>
      <label class="field">Password<input class="input" type="password" bind:value={password} autocomplete="new-password" minlength="8" required /><span class="hint">Eight letters or more. You can add other people later.</span></label>
      {#if loginError}<p class="error" role="alert">{loginError}</p>{/if}
      <button class="btn primary" type="submit" disabled={!name.trim() || password.length < 8}>Start</button>
    </form>
  </main>
{:else if app.signedOut}
  <main class="signin">
    <form class="card" onsubmit={signIn}>
      <div class="brand"><span class="mark"></span>Spool</div>
      <label class="field">Name<input class="input" bind:value={name} autocomplete="username" autocapitalize="none" spellcheck="false" /></label>
      <label class="field">Password<input class="input" type="password" bind:value={password} autocomplete="current-password" /></label>
      {#if loginError}<p class="error">{loginError}</p>{/if}
      <button class="btn primary" type="submit">Sign in</button>
      <details class="muted small"><summary>Forgotten your password?</summary><p>Someone who runs Spool can set a new one under Settings, People. If that is you, run <code>spool password {name.trim() || 'NAME'}</code> on the machine Spool runs on; with Docker, <code>docker exec spool spool password {name.trim() || 'NAME'}</code>.</p></details>
    </form>
  </main>
{:else}
  <div class="shell">
    <nav aria-label="Main">
      <a class="brand" href="#/home"><span class="mark"></span><span class="word">Spool</span></a>
      <div class="links">
        {#each shown as n}
          <a href="#/{n.id}" class:active={active === n.id} aria-current={active === n.id ? 'page' : undefined}>
            <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d={n.icon} fill="currentColor" /></svg>
            <span>{n.label}</span>
            {#if n.id === 'home' && app.attention > 0}<b class="badge">{app.attention}</b>{/if}
            {#if n.id === 'activity' && busy > 0}<b class="badge quiet">{busy}</b>{/if}
          </a>
        {/each}
        {#if askAt}
          <a href={askAt} target="_blank" rel="noreferrer">
            <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d="M11 4h2v7h7v2h-7v7h-2v-7H4v-2h7z" fill="currentColor" /></svg>
            <span>Ask for more</span>
          </a>
        {/if}
      </div>
      {#if app.me && app.signInRequired}
        <div class="who"><span class="truncate">{app.me.name}</span><button class="link" onclick={signOut}>Sign out</button></div>
      {/if}
      {#if app.status && app.manages}
        <a class="mode" href="#/health" class:paused={app.status.paused} class:bad={app.status.problems} aria-current={route.view === 'health' ? 'page' : undefined} title={app.status.paused ? 'Noting what it would fetch, and fetching nothing by itself. See how everything stands.' : 'See how everything stands.'}>
          <i></i>{app.status.problems ? `${app.status.problems} ${app.status.problems === 1 ? 'problem' : 'problems'}` : app.status.paused ? 'Paused' : 'Running'}
        </a>
      {/if}
    </nav>

    <main>
      {#if !app.online}
        <div class="offline" role="status">Lost contact with Spool. Reconnecting…</div>
      {/if}
      {#if !app.manages && !['home', 'library', 'title', 'collection', 'clips', 'album'].includes(route.view)}<div class="empty">Only someone who runs Spool can open this. <a href="#/home">Go home</a></div>
      {:else if route.view === 'home'}<Home />
      {:else if route.view === 'library'}<Library />
      {:else if route.view === 'title'}{#key route.arg}<TitleView id={Number(route.arg)} />{/key}
      {:else if route.view === 'collection'}{#key route.arg}<CollectionView id={Number(route.arg)} />{/key}
      {:else if route.view === 'clips'}<Clips />
      {:else if route.view === 'shared'}<Shared />
      {:else if route.view === 'album'}{#key route.arg}<Album id={Number(route.arg)} />{/key}
      {:else if route.view === 'book'}{#key route.arg}<BookView id={Number(route.arg)} />{/key}
      {:else if route.view === 'wanted'}{#key route.arg}<Wanted id={Number(route.arg)} />{/key}
      {:else if route.view === 'discover'}<Discover />
      {:else if route.view === 'activity'}<Activity />
      {:else if route.view === 'archive'}<Archive />
      {:else if route.view === 'health'}<Health />
      {:else if route.view === 'settings'}<Settings />
      {:else}<div class="empty">Nothing here. <a href="#/home">Go home</a></div>{/if}
    </main>
    <Player />
  </div>
{/if}

<div class="toasts" aria-live="polite">
  {#each app.toasts as t (t.id)}
    <div class="toast" class:error={t.kind === 'error'}>{t.text}{#if t.undo}<button onclick={t.undo}>Undo</button>{/if}</div>
  {/each}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: 212px minmax(0, 1fr);
    min-height: 100dvh;
  }
  nav {
    position: sticky;
    top: 0;
    height: 100dvh;
    display: flex;
    flex-direction: column;
    gap: 22px;
    padding: calc(22px + env(safe-area-inset-top)) 12px calc(18px + env(safe-area-inset-bottom)) max(12px, env(safe-area-inset-left));
    border-right: 1px solid var(--line);
    background: var(--surface);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 10px;
    font: 600 21px/1 var(--serif);
    letter-spacing: -0.01em;
  }
  .mark {
    width: 26px;
    height: 26px;
    flex: none;
    /* Drawn through a mask so the mark takes the accent of whichever theme is showing. */
    background: var(--accent);
    -webkit-mask: url(/mark.svg) center / contain no-repeat;
    mask: url(/mark.svg) center / contain no-repeat;
  }
  .links {
    display: grid;
    gap: 2px;
  }
  .links a {
    display: flex;
    align-items: center;
    gap: 11px;
    height: 38px;
    padding: 0 10px;
    border-radius: 8px;
    color: var(--muted);
    font-weight: 500;
  }
  @media (hover: hover) {
    .links a:hover {
      background: var(--raised);
      color: var(--text);
    }
  }
  .links a.active {
    background: var(--accent-soft);
    color: var(--text);
  }
  .links a.active svg {
    color: var(--accent);
  }
  .badge {
    margin-left: auto;
    min-width: 20px;
    height: 20px;
    padding: 0 6px;
    border-radius: 999px;
    background: var(--warn);
    color: #1b1a17;
    font-size: 12px;
    display: grid;
    place-items: center;
  }
  .badge.quiet {
    background: var(--raised);
    color: var(--muted);
  }
  .who {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    font-size: 13px;
    color: var(--muted);
  }
  .who .link {
    margin-left: auto;
    color: var(--muted);
    text-decoration: underline;
    font-size: 12.5px;
  }
  .who + .mode {
    margin-top: 0;
  }
  .mode {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 10px;
    font-size: 13px;
    color: var(--muted);
  }
  .mode i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }
  .mode.paused i {
    background: var(--warn);
  }
  .mode.bad i {
    background: var(--bad);
  }
  @media (hover: hover) {
    .mode:hover {
      color: var(--text);
    }
  }
  main {
    /* Added to the home screen, the page runs under the status bar and beside the notch. */
    padding: calc(30px + env(safe-area-inset-top)) max(clamp(16px, 3.5vw, 44px), env(safe-area-inset-right)) 80px max(clamp(16px, 3.5vw, 44px), env(safe-area-inset-left));
    min-width: 0;
  }
  .offline {
    margin-bottom: 16px;
    padding: 10px 14px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--warn) 16%, transparent);
    color: var(--warn);
    font-size: 14px;
  }
  .signin {
    min-height: 100dvh;
    display: grid;
    place-items: center;
    padding: max(20px, env(safe-area-inset-top)) 20px max(20px, env(safe-area-inset-bottom));
  }
  .signin form {
    width: min(340px, 100%);
    padding: 26px;
    display: grid;
    gap: 16px;
  }
  .signin .brand {
    padding: 0;
  }
  .signin .btn {
    justify-content: center;
  }
  .signin h1 {
    margin: 0 0 8px;
    font: 600 24px/1.2 var(--serif);
  }
  .signin p {
    margin: 0;
  }
  .error {
    color: var(--bad);
    font-size: 14px;
  }
  .toasts {
    position: fixed;
    right: 18px;
    bottom: 18px;
    display: grid;
    gap: 8px;
    z-index: 50;
    max-width: min(420px, calc(100vw - 36px));
  }
  .toast {
    padding: 11px 14px;
    border-radius: 9px;
    background: var(--text);
    color: var(--bg);
    font-size: 14px;
    box-shadow: var(--shadow);
  }
  .toast button {
    margin-left: 12px;
    padding: 4px 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    font-weight: 650;
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .toast.error {
    background: var(--bad);
    color: #fff;
  }

  @media (max-width: 760px) {
    .shell {
      grid-template-columns: minmax(0, 1fr);
    }
    nav {
      position: fixed;
      top: auto;
      bottom: 0;
      left: 0;
      right: 0;
      height: auto;
      z-index: 20;
      flex-direction: row;
      padding: 6px max(6px, env(safe-area-inset-right)) calc(6px + env(safe-area-inset-bottom)) max(6px, env(safe-area-inset-left));
      border-right: none;
      border-top: 1px solid var(--line);
    }
    nav .brand,
    nav .who,
    nav .mode {
      display: none;
    }
    .links {
      display: flex;
      width: 100%;
      justify-content: space-around;
    }
    .links a {
      flex-direction: column;
      gap: 3px;
      height: 48px;
      padding: 0 2px;
      font-size: 11px;
      justify-content: center;
      position: relative;
      flex: 1;
      min-width: 0;
    }
    .badge {
      position: absolute;
      top: 2px;
      right: calc(50% - 22px);
      min-width: 16px;
      height: 16px;
      font-size: 10.5px;
      padding: 0 4px;
    }
    main {
      padding: calc(18px + env(safe-area-inset-top)) max(14px, env(safe-area-inset-right)) calc(96px + env(safe-area-inset-bottom)) max(14px, env(safe-area-inset-left));
    }
    .toasts {
      bottom: calc(76px + env(safe-area-inset-bottom));
    }
  }
</style>
