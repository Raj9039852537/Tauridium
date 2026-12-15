<script lang="ts">
  import { getBookmarks, openBookmark, removeBookmark, saveBookmark, type Bookmark } from "../lib/bookmarks";

  // Mounted per service (keyed by the parent), so state never crosses services.
  let { serviceId, collapsed, onopen }: { serviceId: string; collapsed: boolean; onopen: () => Promise<void> } = $props();

  let items = $state<Bookmark[]>([]);
  let managing = $state(false);
  let draft = $state<{ id: string | null; title: string; url: string } | null>(null);
  let failure = $state("");

  async function attempt(action: () => Promise<Bookmark[] | void>) {
    failure = "";
    try {
      const next = await action();
      if (next) items = next;
      return true;
    } catch (error) {
      failure = String(error);
      return false;
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!draft) return;
    const { id, title, url } = draft;
    if (await attempt(() => saveBookmark(serviceId, id, title, url))) draft = null;
  }

  const initial = (title: string) => Array.from(title.trim())[0]?.toUpperCase() ?? "•";

  $effect(() => { void attempt(() => getBookmarks(serviceId)); });
</script>

<div class="bookmarks" class:collapsed role="group" aria-label="Bookmarks of this service">
  {#each items as item (item.id)}
    <div class="entry">
      <button type="button" class="open" title={`${item.title}\n${item.url}`} aria-label={item.title}
        onclick={() => attempt(async () => { await openBookmark(serviceId, item.id); await onopen(); })}>
        {collapsed ? initial(item.title) : item.title}
      </button>
      {#if managing && !collapsed}
        <button type="button" class="tool" aria-label={`Edit ${item.title}`} title="Edit"
          onclick={() => (draft = { ...item })}>?</button>
        <button type="button" class="tool" aria-label={`Remove ${item.title}`} title="Remove"
          onclick={() => attempt(() => removeBookmark(serviceId, item.id))}>×</button>
      {/if}
    </div>
  {/each}

  {#if draft && !collapsed}
    <form onsubmit={submit}>
      <input aria-label="Bookmark name" placeholder="Name (optional)" bind:value={draft.title} />
      <input aria-label="Bookmark address" placeholder="https://…" required bind:value={draft.url} />
      <div class="entry">
        <button type="submit" class="tool">Save</button>
        <button type="button" class="tool" onclick={() => (draft = null)}>Cancel</button>
      </div>
    </form>
  {/if}

  <div class="actions">
    <button type="button" class="tool" title="Bookmark the current page" aria-label="Bookmark the current page"
      onclick={() => attempt(() => saveBookmark(serviceId, null, "", null))}>+{collapsed ? "" : " This page"}</button>
    {#if !collapsed}
      <button type="button" class="tool" title="Add an address" onclick={() => (draft = { id: null, title: "", url: "" })}>URL</button>
      {#if items.length}
        <button type="button" class="tool" aria-pressed={managing} onclick={() => (managing = !managing)}>{managing ? "Done" : "Edit"}</button>
      {/if}
    {/if}
  </div>
  {#if failure}<p role="alert" title={failure}>{collapsed ? "!" : failure}</p>{/if}
</div>

<style>
  .bookmarks { display: flex; flex-direction: column; gap: 1px; margin: 0 0 4px 16px; padding-left: 8px; border-left: 2px solid var(--border); }
  .bookmarks.collapsed { margin: 0 0 4px; padding: 0; border: 0; align-items: center; }
  .entry, .actions { display: flex; align-items: center; gap: 2px; min-width: 0; }
  button, input { font-family: inherit; }
  button { border: 1px solid transparent; border-radius: 6px; background: transparent; color: var(--muted); font-size: 12px; cursor: pointer; }
  button:hover { background: var(--hover); color: var(--text2); }
  button:focus-visible { outline: 2px solid var(--accent); outline-offset: -1px; }
  .open { flex: 1; min-width: 0; overflow: hidden; padding: 4px 6px; color: var(--text2); text-align: left; text-overflow: ellipsis; white-space: nowrap; }
  .collapsed .open { flex: none; width: 30px; padding: 4px 0; text-align: center; border-color: var(--border); }
  .tool { flex: none; padding: 3px 6px; }
  form { display: flex; flex-direction: column; gap: 3px; }
  input { box-sizing: border-box; width: 100%; padding: 4px 6px; border: 1px solid var(--border2); border-radius: 6px; background: var(--input); color: var(--text); font-size: 12px; }
  p { margin: 0; color: var(--danger, #d9534f); font-size: 11px; overflow-wrap: anywhere; }
</style>
