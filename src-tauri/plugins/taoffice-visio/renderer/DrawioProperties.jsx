import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { drawioPlainText } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioProjection";

const fields = ["x", "y", "width", "height"];

export function DrawioProperties({ objects, selection, disabled, writable, onSelect, onAction, label }) {
  function apply(event) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const values = {};
    for (const [name, key] of [["label", "value"], ["fillColor", "fillColor"], ["strokeColor", "strokeColor"]]) {
      const value = form.get(name);
      if (typeof value === "string" && value.trim() && value !== selection[key]) values[name] = value;
      if (name === "label" && value === "" && selection.value) values.label = "";
    }
    if (selection.vertex) {
      const geometry = Object.fromEntries(fields.map((field) => [field, Number(form.get(field))]));
      if (fields.some((field) => geometry[field] !== selection[field])) values.geometry = geometry;
    }
    if (Object.keys(values).length) onAction({ type: "update", id: selection.id, values });
  }

  return <aside className="taoffice-drawio-properties" aria-label={label("对象属性", "Object properties")}>
    <label>{label("对象", "Object")}
      <select className="taomni-input" data-testid="taoffice-drawio-object" value={selection?.id ?? ""} disabled={disabled}
        onChange={(event) => onSelect(event.target.value)}>
        <option value="">{label("选择对象", "Select an object")}</option>
        {objects.map((object) => <option key={object.id} value={object.id}>
          {drawioPlainText(object.label) || object.id}
        </option>)}
      </select>
    </label>
    {writable && <div className="taoffice-drawio-actions">
      <Button data-testid="taoffice-drawio-add" disabled={disabled}
        onClick={() => onAction({ type: "add", value: label("矩形", "Rectangle") })}>
        {label("添加矩形", "Add rectangle")}
      </Button>
      <Button data-testid="taoffice-drawio-remove" disabled={disabled || !selection}
        onClick={() => onAction({ type: "remove" })}>
        {label("删除对象", "Delete object")}
      </Button>
    </div>}
    {selection && <form key={selection.id} onSubmit={apply}>
      <fieldset disabled={!writable || disabled}>
        <label>{label("标签", "Label")}
          <input className="taomni-input" data-testid="taoffice-drawio-label" name="label" key={selection.value}
            defaultValue={selection.value} maxLength={4000} />
        </label>
        {selection.vertex && <div className="taoffice-drawio-numbers">{fields.map((field, index) => (
          <label key={field}>{[label("横坐标", "X"), label("纵坐标", "Y"), label("宽度", "Width"), label("高度", "Height")][index]}
            <input className="taomni-input" type="number" name={field} key={selection[field]}
              data-testid={field === "x" ? "taoffice-drawio-x" : undefined}
              defaultValue={selection[field]} min={index > 1 ? 0 : -1000000} max={1000000} step="any" required />
          </label>
        ))}</div>}
        {["fillColor", "strokeColor"].map((name, index) => (
          <label key={name}>{index ? label("描边", "Stroke") : label("填充", "Fill")}
            <input className="taomni-input" name={name} key={selection[name]} onChange={(event) => {
                const value = event.currentTarget.value;
                event.currentTarget.setCustomValidity(!value || value === "none" || CSS.supports("color", value)
                  ? "" : label("请输入有效颜色。", "Enter a valid color."));
              }}
              data-testid={index ? "taoffice-drawio-stroke" : "taoffice-drawio-fill"} defaultValue={selection[name]}
              maxLength={96} />
          </label>
        ))}
        {writable && <Button type="submit" variant="primary" data-testid="taoffice-drawio-apply">
          {label("应用", "Apply")}
        </Button>}
      </fieldset>
    </form>}
  </aside>;
}
