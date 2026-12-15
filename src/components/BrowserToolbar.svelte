<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick } from "svelte";
  import {
    browserFocusBar, browserForget, browserNav, browserOpen, browserPanel, browserState, browserSuggest,
    browserTab, type BrowserTabs, type HistoryEntry, type TabAction,
  } from "../lib/browser";

  /** Reveals the active tab's page, creating it if needed. */
  let { onshow }: { onshow: () => Promise<void> } = $props();

  let tabs = $state<BrowserTabs>({ tabs: [], active: 0 });
  let input = $state<HTMLInputElement>();
  let text = $state("");
  let shown = "";
  let shownKey = -1;
  let editing = false;
  let failure = $state("");

  // "suggest" follows typing; "history" is the full list.
  let listing = $state<"closed" | "suggest" | "history">("closed");
  let matches = $state<HistoryEntry[]>([]);
  let choice = $state(-1);
  let filter = $state("");
  let query = 0;
  const ROW = 30;

  async function list(mode: "suggest" | "history", search: string) {
    const mine = ++query;
    const found = await browserSuggest(search, mode === "history" ? 200 : 8);
    if (mine !== query) return;
    matches = found;
    choice = -1;
    listing = mode === "suggest" && !found.length ? "closed" : mode;
    // The history list takes over the page area; suggestions only push it down.
    await browserPanel(listing === "history" ? 4000 : listing === "suggest" ? matches.length * ROW + 8 : 0);
  }

  async function closeList() {
    query++;
    if (listing === "closed") return;
    listing = "closed";
    await browserPanel(0);
  }

  function pick(url: string) {
    text = url;
    input?.blur();
    void attempt(async () => { await closeList(); await browserOpen(url); });
  }

  async function forget(url: string | null) {
    await attempt(async () => {
      await browserForget(url);
      await list("history", filter);
    });
  }

  function toggleHistory() {
    filter = "";
    void attempt(() => (listing === "history" ? closeList() : list("history", "")));
  }

  function addressKeys(event: KeyboardEvent) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (listing !== "suggest") void attempt(() => list("suggest", text === shown ? "" : text));
      else {
        const step = event.key === "ArrowDown" ? 1 : -1;
        // -1 is the typed text itself.
        choice = ((choice + 1 + step + matches.length + 1) % (matches.length + 1)) - 1;
      }
    } else if (event.key === "Escape") {
      if (listing !== "closed") void attempt(closeList);
      else { text = shown; input?.blur(); }
    }
    if (!event.ctrlKey) event.stopPropagation();
  }

  async function attempt(action: () => Promise<void>) {
    failure = "";
    try { await action(); } catch (error) { failure = String(error); }
  }

  function apply(next: BrowserTabs) {
    tabs = next;
    const url = next.tabs.find((tab) => tab.key === next.active)?.url ?? "";
    const switched = next.active !== shownKey;
    if (switched || (!editing && url !== shown)) {
      text = shown = url;
      shownKey = next.active;
    }
  }

  // Sites change their address and title without telling the window, so ask.
  async function follow() {
    try { apply(await browserState()); } catch { /* The page is still being created. */ }
  }

  async function focusAddress() {
    await browserFocusBar();
    await tick();
    input?.focus();
    input?.select();
  }

  function change(action: TabAction, key: number | null = null) {
    return attempt(async () => {
      input?.blur();
      await closeList();
      apply(await browserTab(action, key));
      await onshow();
      if (!shown) await focusAddress();
    });
  }

  function shortcut(action: string) {
    if (action === "history") toggleHistory();
    else if (action === "address") void attempt(focusAddress);
    else void change(action as TabAction);
  }

  function windowKeys(event: KeyboardEvent) {
    if (!event.ctrlKey || event.altKey || event.metaKey) return;
    const key = event.key.toLowerCase();
    const action = event.shiftKey
      ? (key === "t" ? "reopen" : undefined)
      : ({ t: "new", w: "close", l: "address", pageup: "previous", pagedown: "next", h: "history" } as Record<string, string>)[key];
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    shortcut(action);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (listing === "suggest" && matches[choice]) return pick(matches[choice].url);
    pick(text);
  }

  const name = (tab: { title: string; url: string }) => tab.title || tab.url || "New tab";

  onMount(() => {
    void follow().then(async () => {
      if (!shown) await attempt(focusAddress);
    });
    const timer = setInterval(follow, 700);
    let stop: (() => void) | undefined;
    let gone = false;
    void listen<string>("browser-shortcut", (event) => shortcut(event.payload)).then((unlisten) => {
      if (gone) unlisten();
      else stop = unlisten;
    });
    return () => {
      gone = true;
      stop?.();
      clearInterval(timer);
      void browserPanel(0).catch(() => {});
    };
  });
</script>

<svelte:window onkeydowncapture={windowKeys} />

<div class="browser-top">
  <div class="strip" role="tablist" aria-label="Browser tabs">
    {#each tabs.tabs as tab (tab.key)}
      <div class="browser-tab" class:active={tab.key === tabs.active}>
        <button type="button" role="tab" class="name" aria-selected={tab.key === tabs.active} title={`${name(tab)}\n${tab.url}`}
          onclick={() => change("select", tab.key)}
          onauxclick={(event) => { if (event.button === 1) void change("close", tab.key); }}>{name(tab)}</button>
        <button type="button" class="close" aria-label={`Close ${name(tab)}`} title="Close tab (Ctrl+W)"
          onclick={() => change("close", tab.key)}>×</button>
      </div>
    {/each}
    <button type="button" class="add" aria-label="New tab" title="New tab (Ctrl+T)" onclick={() => change("new")}>+</button>
  </div>
  <form class="bar" onsubmit={submit}>
    <button type="button" aria-label="Back" title="Back" onclick={() => attempt(() => browserNav("back"))}>←</button>
    <button type="button" aria-label="Forward" title="Forward" onclick={() => attempt(() => browserNav("forward"))}>→</button>
    <button type="button" aria-label="Reload page" title="Reload page" onclick={() => attempt(() => browserNav("reload"))}>⟳</button>
    <input bind:this={input} bind:value={text} aria-label="Address or search" placeholder="Type an address or search"
      spellcheck="false" autocomplete="off"
      role="combobox" aria-expanded={listing === "suggest"} aria-controls="browser-suggestions"
      onfocus={() => { editing = true; input?.select(); }}
      onblur={() => { editing = false; if (listing === "suggest") void attempt(closeList); }}
      oninput={() => attempt(() => (text.trim() ? list("suggest", text) : closeList()))}
      onkeydown={addressKeys} />
    <button type="button" aria-label="History" title="History (Ctrl+H)" aria-pressed={listing === "history"} onclick={toggleHistory}>🕘</button>
    {#if failure}<span role="alert" title={failure}>{failure}</span>{/if}
  </form>

  {#if listing === "suggest"}
    <ul class="list" id="browser-suggestions" role="listbox" aria-label="Suggestions">
      {#each matches as entry, index (entry.url)}
        <li role="option" aria-selected={index === choice}>
          <!-- Pressing keeps the address bar focused, so the list survives to the click. -->
          <button type="button" tabindex="-1" onmousedown={(event) => event.preventDefault()} onclick={() => pick(entry.url)}>
            <span class="title">{entry.title || entry.url}</span><span class="address">{entry.url}</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else if listing === "history"}
    <div class="history" role="region" aria-label="History">
      <div class="head">
        <input aria-label="Search history" placeholder="Search history" bind:value={filter}
          oninput={() => attempt(() => list("history", filter))} />
        <button type="button" onclick={() => forget(null)} disabled={!matches.length}>Clear all history</button>
        <button type="button" onclick={() => attempt(closeList)}>Close</button>
      </div>
      <ul class="list">
        {#each matches as entry (entry.url)}
          <li>
            <button type="button" onclick={() => pick(entry.url)}>
              <span class="title">{entry.title || entry.url}</span><span class="address">{entry.url}</span>
            </button>
            <button type="button" class="close" aria-label={`Forget ${entry.url}`} title="Remove from history"
              onclick={() => forget(entry.url)}>×</button>
          </li>
        {:else}
          <li class="address">Nothing here yet.</li>
        {/each}
      </ul>
    </div>
  {/if}
</div>

<style>
  button, input { font-family: inherit; }
  .browser-top { position: absolute; top: 0; left: 0; right: 0; z-index: 1; height: 78px; }
  .strip { box-sizing: border-box; height: 34px; display: flex; align-items: flex-end; gap: 2px; padding: 4px 8px 0; min-width: 0; }
  .browser-tab { flex: 0 1 180px; min-width: 0; height: 30px; display: flex; align-items: center; border: 1px solid transparent; border-bottom: 0; border-radius: 8px 8px 0 0; }
  .browser-tab.active { border-color: var(--border); background: var(--hover); }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: left; padding: 0 4px 0 10px; font-size: 12px; }
  button { border: 0; background: transparent; color: var(--text2); cursor: pointer; }
  .close { flex: none; width: 22px; height: 22px; padding: 0; border-radius: 6px; }
  .add { flex: none; width: 28px; height: 28px; border-radius: 8px; }
  .close:hover, .add:hover, .bar button:hover { background: var(--hover); }
  .bar { box-sizing: border-box; height: 44px; display: flex; align-items: center; gap: 4px; padding: 0 8px; border-top: 1px solid var(--border); border-bottom: 1px solid var(--border); }
  .bar button { width: 30px; height: 30px; flex: none; border-radius: 8px; }
  input { flex: 1; min-width: 0; height: 30px; box-sizing: border-box; padding: 0 12px; border: 1px solid var(--border2); border-radius: 15px; background: var(--input); color: var(--text); }
  .list { list-style: none; margin: 0; padding: 4px 8px; background: var(--panel); }
  li { display: flex; align-items: center; height: 30px; }
  li button:first-child { flex: 1; min-width: 0; height: 30px; display: flex; gap: 12px; align-items: center; padding: 0 10px; border-radius: 6px; text-align: left; }
  li[aria-selected="true"] button, li button:hover { background: var(--hover); }
  .title { flex: 0 1 45%; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .address { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--muted); font-size: 12px; }
  .history { height: calc(100vh - 78px); display: flex; flex-direction: column; background: var(--panel); }
  .history .list { flex: 1; min-height: 0; overflow-y: auto; }
  .head { display: flex; gap: 8px; align-items: center; padding: 8px; }
  .head button { border: 1px solid var(--border2); border-radius: 8px; height: 30px; padding: 0 10px; }
  [role="alert"] { max-width: 35%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--danger, #d9534f); font-size: 12px; }
</style>
