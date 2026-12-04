// Keep draw.io's menu registry and action handlers, including their live enabled state.
function installDiagramMenu(ui, locale) {
  const opener = document.createElement("button");
  opener.type = "button";
  opener.className = "taoffice-diagram-menu";
  opener.textContent = "☰";
  opener.title = locale === "zh-CN" ? "主菜单" : "Main menu";
  opener.setAttribute("aria-label", opener.title);
  opener.setAttribute("aria-haspopup", "menu");
  opener.setAttribute("aria-expanded", "false");
  ui.toolbar.container.prepend(opener);
  ui.menubarContainer.hidden = true;
  document.body.classList.add("taoffice-diagram");

  ui.addMenuHandler(opener, (menu, parent) => {
    for (const category of ui.menus.defaultMenuItems) {
      ui.menus.addSubmenu(category, menu, parent);
    }
    opener.setAttribute("aria-expanded", "true");
  });
  document.addEventListener("keydown", (event) => {
    if (event.isComposing || event.key !== "Escape" || ui.currentMenuElt !== opener) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    ui.hideCurrentMenu();
    opener.focus();
  }, true);
  const resetMenu = ui.resetCurrentMenu;
  ui.resetCurrentMenu = function(...args) {
    opener.setAttribute("aria-expanded", "false");
    return resetMenu.apply(this, args);
  };
}
