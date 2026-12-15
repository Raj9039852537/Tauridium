<script lang="ts">
  import { onMount, tick } from "svelte";
  import { browserHistory, browserLocation, browserOpen } from "../lib/browser";

  let input = $state<HTMLInputElement>();
  let text = $state("");
  let shown = "";
  let editing = false;
  let failure = $state("");

  async function attempt(action: () => Promise<void>) {
    failure = "";
    try { await action(); } catch (error) { failure = String(error); }
  }

  // Sites change their address without a page load, so ask for it.
  async function follow() {
    try {
      const url = await browserLocation();
      if (!editing && url !== shown) text = shown = url;
    } catch { /* The webview is still being created. */ }
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    input?.blur();
    void attempt(() => browserOpen(text));
  }

  onMount(() => {
    void follow().then(async () => {
      await tick();
      if (!shown) input?.focus();
    });
    const timer = setInterval(follow, 700);
    return () => clearInterval(timer);
  });
</script>

<form class="browser-bar" onsubmit={submit}>
  <button type="button" aria-label="Back" title="Back" onclick={() => attempt(() => browserHistory("back"))}>?</button>
  <button type="button" aria-label="Forward" title="Forward" onclick={() => attempt(() => browserHistory("forward"))}>?</button>
  <button type="button" aria-label="Reload page" title="Reload page" onclick={() => attempt(() => browserHistory("reload"))}>?</button>
  <input bind:this={input} bind:value={text} aria-label="Address or search" placeholder="Type an address or search"
    spellcheck="false" autocomplete="off"
    onfocus={() => { editing = true; input?.select(); }} onblur={() => (editing = false)}
    onkeydown={(event) => { if (event.key === "Escape") { text = shown; input?.blur(); } event.stopPropagation(); }} />
  {#if failure}<span role="alert" title={failure}>{failure}</span>{/if}
</form>

<style>
  button, input { font-family: inherit; }
  .browser-bar { position: absolute; top: 0; left: 0; right: 0; z-index: 1; box-sizing: border-box; height: 44px; display: flex; align-items: center; gap: 4px; padding: 0 8px; border-bottom: 1px solid var(--border); }
  button { width: 30px; height: 30px; flex: none; border: 1px solid transparent; border-radius: 8px; background: transparent; color: var(--text2); font: inherit; cursor: pointer; }
  button:hover { background: var(--hover); border-color: var(--border); }
  input { flex: 1; min-width: 0; height: 30px; box-sizing: border-box; padding: 0 12px; border: 1px solid var(--border2); border-radius: 15px; background: var(--input); color: var(--text); font: inherit; }
  span { max-width: 35%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--danger, #d9534f); font-size: 12px; }
</style>
