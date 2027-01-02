(() => {
    if (window.__malaktTranslation) return
    const skipped = 'script, style, noscript, textarea, code, pre, kbd, samp, svg, [translate="no"], .notranslate, [contenteditable]:not([contenteditable="false"])'
    let taken = []
    let changed = []
    window.__malaktTranslation = {
        take() {
            const done = new Set(changed.map((change) => change.node))
            const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT)
            taken = []
            while (walker.nextNode()) {
                const node = walker.currentNode
                if (done.has(node) || !/\p{L}/u.test(node.data)) continue
                if (!node.parentElement || node.parentElement.closest(skipped)) continue
                taken.push(node)
            }
            return taken.map((node) => node.data.trim())
        },
        put(texts) {
            taken.forEach((node, i) => {
                if (typeof texts[i] !== 'string') return
                const before = node.data
                const option = node.parentElement?.closest('option:not([value])')
                if (option) option.setAttribute('value', option.value)
                node.data = before.match(/^\s*/)[0] + texts[i] + before.match(/\s*$/)[0]
                changed.push({ node, before, option })
            })
            taken = []
        },
        restore() {
            changed.forEach((change) => {
                change.node.data = change.before
                change.option?.removeAttribute('value')
            })
            changed = []
            taken = []
        },
        translated() {
            return changed.length > 0
        },
        toggle() {
            if (!changed.length) return this.take()
            this.restore()
            return null
        },
    }
})()
