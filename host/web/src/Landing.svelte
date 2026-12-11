<script lang="ts">
    // Landing — thin Svelte 5 view over `host/web/memex/ui/landing.svelte.lina`.
    // r[impl app.landing.quiz] r[impl app.landing.return] r[impl app.landing.open-all]
    import { APP_NAME } from './brand.ts';
    import UiIcon from './UiIcon.svelte';
    import { dialogFocus } from './app/dialogfocus';
    import { LandingModel, type LandingProps } from './ui/landing.gen.svelte';

    let props: LandingProps = $props();
    const m = new LandingModel(() => props, import.meta.env.BASE_URL);
    $effect(() => m.focusHeadingEffect());
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="landing" bind:this={m.root} role="dialog" aria-modal="true" aria-label="Pick where to start" tabindex="-1" onkeydown={(e) => m.keyAnswer(e)} use:dialogFocus>
    <div class="col">
        <header>
            <span class="brand">{APP_NAME}</span>
        </header>

        {#if m.screen === 'pick'}
            <p class="lede">Pick one to open your first live page.</p>
            <h1 tabindex="-1">{m.q.ask}</h1>
            <div class="choices" role="group" aria-label={m.q.ask}>
                {#each m.q.choices as c (c.value)}
                    {@const first = m.firstPick(c.value)}
                    <a
                        class="choice"
                        href={m.hrefFor(first.name)}
                        data-answer={c.value}
                        data-first={first.name}
                        onclick={(e) => m.pickPath(e, c.value)}
                    >
                        <span class="icon"><UiIcon path={c.icon.path} size={24} /></span>
                        <span class="label">{c.label}</span>
                        {#if c.hint}<span class="chint">{c.hint}</span>{/if}
                    </a>
                {/each}
            </div>
            <nav class="foot">
                <button type="button" class="link writenow" onclick={(e) => m.writeNow(e)}>Write now</button>
                <a class="link skip" href="#/welcome" onclick={(e) => m.skip(e)}>Skip, just show me around</a>
            </nav>
        {:else if m.result}
            <p class="lede">Open any step below, or pick another path.</p>
            <h1 tabindex="-1">Path: {m.result.persona.name}.</h1>
            <p class="blurb">{m.result.persona.blurb}</p>
            <ol class="picks">
                {#each m.result.picks as p, i (p.name)}
                    <li>
                        <a href={m.hrefFor(p.name)} onclick={(e) => m.opened(e)} data-page={p.name}>
                            <span class="n" aria-hidden="true">{i + 1}</span>
                            <span class="t">
                                <span class="title">{p.title}</span>
                                <span class="why">{p.why}</span>
                                {#if p.laptopOnly}<span class="tag">best on a laptop</span>{/if}
                            </span>
                        </a>
                    </li>
                {/each}
            </ol>
            <div class="acts">
                <a class="primary" href={m.hrefFor(m.result.picks[0].name)} onclick={(e) => m.opened(e)} data-act="first">Start with the first</a>
                <button type="button" class="secondary" onclick={() => m.openAll()} data-act="all">Open all {m.result.picks.length} in tabs</button>
            </div>
            {#if m.blocked}<p class="blocked" role="status">{m.blocked}</p>{/if}
            <nav class="foot more">
                {#if m.result.persona.more}
                    <a class="link" href={m.hrefFor(m.result.persona.more.name)} onclick={(e) => m.opened(e)}>More: {m.result.persona.more.title}</a>
                {/if}
                <a class="link" href={m.hrefFor('guide/journeys')} onclick={(e) => m.opened(e)}>All journeys</a>
                <a class="link" href="#/welcome" onclick={(e) => m.opened(e)}>Front porch</a>
                <button type="button" class="link" onclick={() => m.retake()} data-act="retake">Pick another path</button>
                <button type="button" class="link" onclick={() => m.leave()}>Close</button>
            </nav>
        {/if}
        <p class="legal"><a class="link" href="/privacy/">Privacy: what we keep</a> · <a class="link" href="/downloads/">Android app</a></p>
    </div>
</div>

<style>
    .landing {
        --bg: #f4f2ed;
        --ink: #23242a;
        --dim: #62646d;
        --card: #ffffff;
        --line: #d9d6ce;
        --accent: #3360d6;
        --accent-ink: #ffffff;
        --soft: #e8eefc;
        position: fixed;
        inset: 0;
        z-index: 100000;
        overflow-y: auto;
        -webkit-overflow-scrolling: touch;
        background: var(--bg);
        color: var(--ink);
        font-family: ui-sans-serif, system-ui, -apple-system, 'Segoe UI', sans-serif;
        font-size: 17px;
        line-height: 1.45;
        outline: none;
    }
    :global(:root[data-theme='dark']) .landing {
        --bg: #18191c;
        --ink: #e2e3e6;
        --dim: #9a9ca5;
        --card: #232429;
        --line: #393a41;
        --accent: #7aa2f7;
        --accent-ink: #10121a;
        --soft: #263150;
    }
    .col {
        box-sizing: border-box;
        max-width: 680px;
        margin: 0 auto;
        padding: 20px 16px 40px;
    }
    header {
        display: flex;
        align-items: center;
        justify-content: space-between;
        margin-bottom: 24px;
    }
    .brand {
        font-size: 22px;
        font-weight: 600;
        letter-spacing: 0.02em;
    }
    .lede {
        margin: 0 0 8px;
        color: var(--dim);
    }
    h1 {
        margin: 0 0 18px;
        font-size: 28px;
        line-height: 1.2;
        font-weight: 650;
        outline: none;
    }
    .blurb {
        margin: -6px 0 18px;
        color: var(--dim);
    }
    .choices {
        display: grid;
        grid-template-columns: 1fr;
        gap: 10px;
    }
    .choice {
        box-sizing: border-box;
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 4px;
        min-height: 64px;
        padding: 12px 14px;
        border: 1.5px solid var(--line);
        border-radius: 12px;
        background: var(--card);
        color: inherit;
        font: inherit;
        text-align: left;
        text-decoration: none;
        cursor: pointer;
        touch-action: manipulation;
    }
    .choice:hover {
        border-color: var(--accent);
    }
    .choice:focus-visible,
    .picks a:focus-visible,
    .primary:focus-visible,
    .secondary:focus-visible,
    .link:focus-visible {
        outline: 3px solid var(--accent);
        outline-offset: 2px;
    }
    .icon {
        display: flex;
        color: var(--accent);
    }
    .label {
        font-weight: 600;
    }
    .chint {
        color: var(--dim);
        font-size: 14.5px;
        line-height: 1.35;
    }
    .foot {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: space-between;
        gap: 8px 16px;
        margin-top: 24px;
    }
    .foot .skip {
        margin-left: auto;
    }
    .writenow {
        font-weight: 700;
    }
    .foot.more {
        justify-content: flex-start;
    }
    .legal {
        margin: 32px 0 0;
        font-size: 15px;
    }
    .legal .link {
        color: var(--dim);
    }
    .link {
        display: inline-flex;
        align-items: center;
        min-height: 44px;
        padding: 0 4px;
        border: 0;
        background: none;
        color: var(--accent);
        font: inherit;
        text-decoration: underline;
        text-underline-offset: 3px;
        cursor: pointer;
    }
    .picks {
        margin: 0;
        padding: 0;
        list-style: none;
        display: flex;
        flex-direction: column;
        gap: 8px;
    }
    .picks a {
        display: flex;
        gap: 12px;
        align-items: flex-start;
        padding: 12px 14px;
        min-height: 44px;
        border: 1.5px solid var(--line);
        border-radius: 12px;
        background: var(--card);
        color: inherit;
        text-decoration: none;
    }
    .picks a:hover {
        border-color: var(--accent);
    }
    .n {
        flex: none;
        width: 26px;
        height: 26px;
        border-radius: 13px;
        background: var(--soft);
        color: var(--accent);
        font-weight: 650;
        font-size: 15px;
        display: grid;
        place-items: center;
    }
    .t {
        display: flex;
        flex-direction: column;
        gap: 2px;
        min-width: 0;
    }
    .title {
        font-weight: 600;
        color: var(--accent);
    }
    .why {
        color: var(--dim);
        font-size: 15px;
    }
    .tag {
        align-self: flex-start;
        margin-top: 2px;
        padding: 1px 8px;
        border-radius: 8px;
        border: 1px solid var(--line);
        color: var(--dim);
        font-size: 13px;
    }
    .acts {
        display: flex;
        flex-wrap: wrap;
        gap: 10px;
        margin-top: 18px;
    }
    .primary,
    .secondary {
        flex: 1 1 200px;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        min-height: 52px;
        padding: 0 18px;
        border-radius: 12px;
        font: inherit;
        font-weight: 600;
        text-decoration: none;
        cursor: pointer;
    }
    .primary {
        background: var(--accent);
        color: var(--accent-ink);
        border: 0;
    }
    .secondary {
        background: transparent;
        color: var(--accent);
        border: 1.5px solid var(--accent);
    }
    .blocked {
        margin: 12px 0 0;
        padding: 10px 12px;
        border-radius: 10px;
        background: var(--soft);
        font-size: 15px;
    }
    @media (min-width: 520px) {
        .choices {
            grid-template-columns: 1fr 1fr;
        }
    }
    @media (min-width: 560px) {
        .col {
            padding-top: 40px;
        }
        h1 {
            font-size: 32px;
        }
    }
</style>
