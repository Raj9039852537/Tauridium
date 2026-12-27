<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount, tick } from "svelte";
  import { browserFocusBar, getServiceTabs, serviceTab, serviceTabNav, serviceTabOpen, type BrowserTab, type BrowserTabs } from "../lib/browser";

  /** Reveals the service's active tab, creating its page if needed. */
  let { serviceId, serviceName, onshow, extraActive = $bindable(false) }:
    { serviceId: string; serviceName: string; onshow: () => Promise<void>; extraActive?: boolean } = $props();

  let tabs = $state<BrowserTabs>({ tabs: [], active: 0 });
  let failure = $state("");
  let input = $state<HTMLInputElement>();
  let text = $state("");
  let shown = "";
  let shownKey = -1;
  let editing = false;

  async function attempt(action: () => Promise<void>) {
    failure = "";
    try { await action(); } catch (error) { failure = String(error); }
  }

  async function refresh(id: string) {
    const next = await getServiceTabs(id);
    // Ignore an answer for a service switched away from.
    if (id !== serviceId) return;
    tabs = next;
    const current = next.tabs.find((tab) => tab.key === next.active);
    const url = current && current.key !== 0 ? current.url : "";
    // Keep what is being typed; show the address of a tab just switched to.
    if (next.active !== shownKey || (!editing && url !== shown)) {
      text = shown = url;
      shownKey = next.active;
    }
  }

  async function focusAddress() {
    await browserFocusBar();
    await tick();
    input?.focus();
    input?.select();
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const typed = text;
    input?.blur();
    void attempt(() => serviceTabOpen(serviceId, typed));
  }

  function change(action: "select" | "close" | "reopen" | "next" | "previous", key: number | null = null) {
    return attempt(async () => {
      tabs = await serviceTab(serviceId, action, key);
      await onshow();
    });
  }

  const name = (tab: BrowserTab) => (tab.key === 0 ? serviceName : tab.title || tab.url);

  function windowKeys(event: KeyboardEvent) {
    if (tabs.tabs.length < 2 || !event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    const key = event.key.toLowerCase();
    if (key === "l" && tabs.active !== 0) {
      event.preventDefault();
      event.stopPropagation();
      void attempt(focusAddress);
      return;
    }
    const action = ({ w: "close", pageup: "previous", pagedown: "next" } as const)[key as "w" | "pageup" | "pagedown"];
    if (!action) return;
    event.preventDefault();
    event.stopPropagation();
    void change(action);
  }

  $effect(() => { extraActive = tabs.active !== 0; });

  $effect(() => {
    const id = serviceId;
    tabs = { tabs: [], active: 0 };
    void attempt(() => refresh(id));
  });

  onMount(() => {
    const stops: (() => void)[] = [];
    let gone = false;
    const on = (event: string, run: (payload: string) => void) =>
      void listen<string>(event, (message) => run(message.payload)).then((stop) => {
        if (gone) stop();
        else stops.push(stop);
      });
    on("service-tabs-opened", (id) => {
      if (id === serviceId) void attempt(async () => { await refresh(id); await onshow(); });
    });
    on("service-tabs-updated", (id) => {
      if (id === serviceId) void attempt(() => refresh(id));
    });
    on("browser-shortcut", (action) => {
      if (action === "address") void attempt(focusAddress);
      else void change(action as "close" | "previous" | "next");
    });
    // Pages change their address without telling the window, so ask.
    const timer = setInterval(() => {
      if (tabs.active !== 0 && !editing) void attempt(() => refresh(serviceId));
    }, 700);
    return () => {
      clearInterval(timer);
      extraActive = false;
      gone = true;
      for (const stop of stops) stop();
    };
  });
</script>

<svelte:window onkeydowncapture={windowKeys} />

{#if tabs.tabs.length > 1}
  <div class="strip" role="tablist" aria-label={`Tabs of ${serviceName}`}>
    {#each tabs.tabs as tab (tab.key)}
      <div class="service-tab" class:active={tab.key === tabs.active}>
        <button type="button" role="tab" class="name" aria-selected={tab.key === tabs.active}
          title={tab.key === 0 ? serviceName : `${name(tab)}\n${tab.url}`}
          onclick={() => change("select", tab.key)}
          onauxclick={(event) => { if (event.button === 1 && tab.key !== 0) void change("close", tab.key); }}>{name(tab)}</button>
        {#if tab.key !== 0}
          <button type="button" class="close" aria-label={`Close ${name(tab)}`} title="Close tab (Ctrl+W)"
            onclick={() => change("close", tab.key)}>×</button>
        {/if}
      </div>
    {/each}
    {#if failure}<span role="alert" title={failure}>{failure}</span>{/if}
  </div>
  {#if tabs.active !== 0}
    <form class="address-bar" onsubmit={submit}>
      <button type="button" aria-label="Back" title="Back" onclick={() => attempt(() => serviceTabNav(serviceId, "back"))}>←</button>
      <button type="button" aria-label="Forward" title="Forward" onclick={() => attempt(() => serviceTabNav(serviceId, "forward"))}>→</button>
      <button type="button" aria-label="Reload page" title="Reload page" onclick={() => attempt(() => serviceTabNav(serviceId, "reload"))}>⟳</button>
      <input bind:this={input} bind:value={text} aria-label="Address or search" placeholder="Type an address or search"
        spellcheck="false" autocomplete="off"
        onfocus={() => { editing = true; input?.select(); }}
        onblur={() => { editing = false; }}
        onkeydown={(event) => { if (event.key === "Escape") { text = shown; input?.blur(); } }} />
    </form>
  {/if}
{/if}

<style>
  button { font-family: inherit; border: 0; background: transparent; color: var(--text2); cursor: pointer; }
  .strip { position: absolute; top: 0; left: 0; right: 0; z-index: 1; box-sizing: border-box; height: 34px; display: flex; align-items: flex-end; gap: 2px; padding: 4px 8px 0; min-width: 0; border-bottom: 1px solid var(--border); }
  .service-tab { flex: 0 1 180px; min-width: 0; height: 29px; display: flex; align-items: center; border: 1px solid transparent; border-bottom: 0; border-radius: 8px 8px 0 0; }
  .service-tab.active { border-color: var(--border); background: var(--hover); }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: left; padding: 0 4px 0 10px; font-size: 12px; }
  .close { flex: none; width: 22px; height: 22px; padding: 0; border-radius: 6px; }
  .close:hover { background: var(--hover); }
  .address-bar { position: absolute; top: 34px; left: 0; right: 0; z-index: 1; box-sizing: border-box; height: 44px; display: flex; align-items: center; gap: 4px; padding: 0 8px; border-bottom: 1px solid var(--border); }
  .address-bar button { width: 30px; height: 30px; flex: none; border-radius: 8px; }
  .address-bar button:hover { background: var(--hover); }
  input { flex: 1; min-width: 0; height: 30px; box-sizing: border-box; padding: 0 12px; border: 1px solid var(--border2); border-radius: 15px; background: var(--input); color: var(--text); font-family: inherit; }
  [role="alert"] { align-self: center; max-width: 35%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--danger, #d9534f); font-size: 12px; }
</style>
