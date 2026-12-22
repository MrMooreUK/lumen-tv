const modes = {
  Live: ["●  LIVE PREVIEW", "Beyond the Ridge", "21:30–22:15 · Field Notes", ["Field Notes","City After Dark","Wild Horizons"]],
  Guide: ["▦  PROGRAMME GUIDE", "What’s on tonight", "Now · Later · Next day", ["21:30 Field Notes","22:15 Night Train","23:00 The Long Coast"]],
  Library: ["▷  ON DEMAND", "Night Signal", "Continue watching · Episode 3", ["Night Signal","Paper Moon","Wild Horizons"]]
};
const tv = document.querySelector("#preview");
for (const button of document.querySelectorAll("[data-mode]")) {
  button.addEventListener("click", () => {
    const mode = button.dataset.mode;
    const [label,title,description,tiles] = modes[mode];
    tv.dataset.current = mode;
    document.querySelector('#guide-view').hidden = mode !== 'Guide';
    document.querySelector('#tiles').hidden = mode === 'Guide';
    for (const sibling of document.querySelectorAll("[data-mode]")) sibling.setAttribute("aria-pressed", String(sibling === button));
    for (const item of tv.querySelectorAll("[data-label]")) item.classList.toggle("on", item.dataset.label === mode);
    document.querySelector("#screen-label").textContent = label;
    document.querySelector("#screen-title").textContent = title;
    document.querySelector("#screen-desc").textContent = description;
    document.querySelectorAll("#tiles b").forEach((item, index) => { item.textContent = tiles[index]; });
    document.querySelector("#preview-status").textContent = mode + " mockup: " + title;
  });
}
