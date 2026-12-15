<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick } from "svelte";
  import {
    browserFocusBar, browserNav, browserOpen, browserState, browserTab,
    type BrowserTabs, type TabAction,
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
      apply(await browserTab(action, key));
      await onshow();
      if (!shown) await focusAddress();
    });
  }

  function shortcut(action: string) {
    if (action === "address") void attempt(focusAddress);
    else void change(action as TabAction);
  }

  function windowKeys(event: KeyboardEvent) {
    if (!event.ctrlKey || event.altKey || event.metaKey) return;
    const key = event.key.toLowerCase();
    const action = event.shiftKey
      ? (key === "t" ? "reopen" : undefined)
      : ({ t: "new", w: "close", l: "address", pageup: "previous", pagedown: "next" } as Record<string, string>)[key];
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    shortcut(action);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    input?.blur();
    void attempt(() => browserOpen(text));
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
    return () => { gone = true; stop?.(); clearInterval(timer); };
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
      onfocus={() => { editing = true; input?.select(); }} onblur={() => (editing = false)}
      onkeydown={(event) => { if (event.key === "Escape") { text = shown; input?.blur(); } if (!event.ctrlKey) event.stopPropagation(); }} />
    {#if failure}<span role="alert" title={failure}>{failure}</span>{/if}
  </form>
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
  span { max-width: 35%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--danger, #d9534f); font-size: 12px; }
</style>
