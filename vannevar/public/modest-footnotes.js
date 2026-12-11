function openFootnote(hash) {
    const note = document.getElementById(hash.slice(1));
    if (note?.matches('details.fnote')) note.open = true;
}

for (const marker of document.querySelectorAll('sup.fnm a[href^="#fn-"]')) {
    marker.addEventListener('click', (event) => {
        if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
        openFootnote(marker.hash);
    });
}

openFootnote(location.hash);
window.addEventListener('hashchange', () => openFootnote(location.hash));
