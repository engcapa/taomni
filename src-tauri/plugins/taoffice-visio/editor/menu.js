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
  // Text editing swaps all children of toolbar.container. Its parent stays mounted.
  ui.toolbarContainer.prepend(opener);
  ui.menubarContainer.hidden = true;
  document.body.classList.add("taoffice-diagram");

  ui.addMenuHandler(opener, (menu, parent) => {
    const parents = new WeakMap();
    // Some top-level factories omit the parent when adding rows and separators.
    // Give those calls the category row while preserving explicit nested parents.
    let categoryRow;
    const addSeparator = menu.addSeparator;
    menu.addSeparator = function(parent, ...args) {
      return addSeparator.call(this, parent || categoryRow, ...args);
    };
    const addItem = menu.addItem;
    menu.addItem = function(label, image, action, parent, icon, enabled, active, ...rest) {
      parent ||= categoryRow;
      const row = addItem.call(this, label, image, action, parent, icon, enabled, active, ...rest);
      if (!row) return row;
      row.tabIndex = -1;
      row.setAttribute("role", "menuitem");
      row.setAttribute("aria-disabled", String(enabled === false || active === false));
      parents.set(row, parent || menu);
      row.addEventListener("keydown", (event) => {
        if (event.isComposing) return;
        const owner = parents.get(row);
        const rows = [...owner.tbody.rows].filter(item => item.getAttribute("aria-disabled") === "false");
        const index = rows.indexOf(row);
        const first = rows[0];
        if (!first) return;
        let next;
        switch (event.key) {
          case "Home": next = first; break;
          case "End": next = rows.at(-1); break;
          case "ArrowDown": next = rows[(index + 1) % rows.length]; break;
          case "ArrowUp": next = rows[(index + rows.length - 1) % rows.length]; break;
          case "Enter":
          case " ":
          case "ArrowRight":
            if (row.div) {
              menu.hideSubmenu(owner);
              owner.activeRow = row;
              menu.showSubmenu(owner, row);
              next = row.tbody.querySelector('[aria-disabled="false"]');
            } else if (event.key !== "ArrowRight" && action) {
              ui.hideCurrentMenu();
              opener.focus();
              action(event);
            }
            break;
          case "Escape":
          case "ArrowLeft":
            if (owner !== menu) {
              menu.hideSubmenu(parents.get(owner));
              next = owner;
            } else {
              ui.hideCurrentMenu();
              next = opener;
            }
            break;
          case "Tab":
            ui.hideCurrentMenu();
            opener.focus();
            return;
          default:
            if (event.key.length !== 1 || event.metaKey || event.ctrlKey || event.altKey) return;
            next = rows.slice(index + 1).concat(rows.slice(0, index + 1)).find(item =>
              item.innerText.trimStart().toLocaleLowerCase().startsWith(event.key.toLocaleLowerCase()));
        }
        event.stopPropagation();
        event.preventDefault();
        next?.focus({ preventScroll: true });
      });
      return row;
    };
    for (const category of ui.menus.defaultMenuItems) {
      const group = ui.menus.get(category);
      if (!group || ui.menus.hiddenMenuItems?.[category]) continue;
      categoryRow = menu.addItem(mxResources.get(category), null, null, parent, null, group.isEnabled());
      ui.menus.addMenu(category, menu, categoryRow);
      categoryRow = null;
    }
    menu.div.setAttribute("role", "menu");
    for (const row of menu.tbody.rows) {
      if (row.div) row.setAttribute("aria-haspopup", "menu");
    }
    opener.setAttribute("aria-expanded", "true");
    queueMicrotask(() => {
      if (document.activeElement === opener && ui.currentMenu === menu) {
        menu.tbody.querySelector('[aria-disabled="false"]')?.focus({ preventScroll: true });
      }
    });
  });
  document.addEventListener("keydown", (event) => {
    if (event.target.closest?.('[role="menuitem"]') || event.isComposing || event.key !== "Escape" || ui.currentMenuElt !== opener) return;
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
