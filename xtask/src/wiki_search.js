// The wiki's search, in the place of mdBook's own matching (RFC-0056): mdBook reads every page as
// English, so it drops the accent a word starts with and finds "essência" only when typed with its
// accent. Here a word is found with or without accents, whole or in part, and a result holds every
// word that was typed. mdBook still draws the box and the results.
"use strict";
(function () {
    // Accents go one letter for one, so that a place in the plain text is the same place in the text.
    const plain = function (text) {
        return Array.from(text.toLowerCase(), function (letter) {
            return letter.normalize("NFD")[0];
        }).join("");
    };

    // What a word found there is worth, by where it is found.
    const WORTH = { title: 20, breadcrumbs: 5, body: 1 };

    const score = function (page, words) {
        let sum = 0;
        for (const word of words) {
            let best = 0;
            for (const field in WORTH) {
                const at = page[field].indexOf(word);
                if (at >= 0) {
                    // The start of a word is worth more than its middle.
                    const starts = at === 0 || !/[\p{L}\p{N}]/u.test(page[field][at - 1]);
                    best = Math.max(best, WORTH[field] * (starts ? 2 : 1));
                }
            }
            if (best === 0) {
                return 0;
            }
            sum += best;
        }
        return sum;
    };

    const load = elasticlunr.Index.load;
    elasticlunr.Index.load = function (saved) {
        const index = load.call(this, saved);
        const pages = Object.entries(index.documentStore.docs).map(function ([ref, doc]) {
            const page = { ref: ref, doc: doc };
            for (const field in WORTH) {
                page[field] = plain(doc[field] || "");
            }
            return page;
        });
        index.search = function (typed) {
            const words = plain(typed).split(/\s+/).filter(Boolean);
            if (words.length === 0) {
                return [];
            }
            return pages
                .map(function (page) {
                    return { ref: page.ref, doc: page.doc, score: score(page, words) };
                })
                .filter(function (result) {
                    return result.score > 0;
                })
                .sort(function (a, b) {
                    return b.score - a.score || a.ref - b.ref;
                });
        };
        return index;
    };
    // What the box marks in a result goes by the same reading.
    elasticlunr.stemmer = plain;
})();
