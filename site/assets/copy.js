for (const button of document.querySelectorAll(".commands button, .copy-btn")) {
  const code = button.parentElement.querySelector("code");
  const ja = document.documentElement.lang === "ja";
  const original = [...button.childNodes];
  const label = button.getAttribute("aria-label");
  let timer;
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(code.textContent.trim());
      button.textContent = ja ? "コピー済み" : "Copied";
    } catch {
      const range = document.createRange();
      range.selectNodeContents(code);
      getSelection().removeAllRanges();
      getSelection().addRange(range);
      button.textContent = ja ? "選択済み" : "Selected";
    }
    button.setAttribute("aria-label", button.textContent);
    clearTimeout(timer);
    timer = setTimeout(() => {
      button.replaceChildren(...original);
      if (label) button.setAttribute("aria-label", label);
      else button.removeAttribute("aria-label");
    }, 1800);
  };
}
