(function () {
  const root = document.documentElement;
  const saved = localStorage.getItem("rubicon-theme");
  if (saved === "light" || saved === "dark") {
    root.setAttribute("data-theme", saved);
  }

  document.addEventListener("click", (e) => {
    const themeBtn = e.target.closest("[data-toggle-theme]");
    if (themeBtn) {
      const current = root.getAttribute("data-theme");
      const prefersDark = window.matchMedia("(prefers-color-scheme: dark)").matches;
      const isDark = current ? current === "dark" : prefersDark;
      const next = isDark ? "light" : "dark";
      root.setAttribute("data-theme", next);
      localStorage.setItem("rubicon-theme", next);
      return;
    }
  });

  // Make overflowing code samples and tables reachable from the keyboard.
  const overflow = new ResizeObserver(entries => {
    for (const { target } of entries) {
      if (target.scrollWidth > target.clientWidth) target.tabIndex = 0;
      else target.removeAttribute("tabindex");
    }
  });
  document.querySelectorAll("pre, .table-wrap").forEach(el => overflow.observe(el));

  // Rules search & filter (on rules.html)
  const searchInput = document.getElementById("rule-search");
  const familySelect = document.getElementById("rule-family");
  const sevSelect = document.getElementById("rule-severity");
  const countEl = document.getElementById("rule-count");

  if (searchInput && familySelect && sevSelect) {
    const cards = Array.from(document.querySelectorAll(".rule-card"));
    const applyFilter = () => {
      const q = searchInput.value.trim().toLowerCase();
      const fam = familySelect.value;
      const sev = sevSelect.value;
      let visible = 0;
      cards.forEach((card) => {
        const code = card.dataset.code || "";
        const cardFam = card.dataset.family || "";
        const cardSev = card.dataset.severity || "";
        const text = (card.dataset.search || "").toLowerCase();
        const ok =
          (!fam || cardFam === fam) &&
          (!sev || cardSev === sev) &&
          (!q || code.toLowerCase().includes(q) || text.includes(q));
        card.style.display = ok ? "" : "none";
        if (ok) visible += 1;
      });
      if (countEl) countEl.textContent = String(visible);
    };
    searchInput.addEventListener("input", applyFilter);
    familySelect.addEventListener("change", applyFilter);
    sevSelect.addEventListener("change", applyFilter);
    applyFilter();
  }
})();
