import { Text } from "nsh";
import { Button, Select } from "nsh/base";

export const fieldClass =
  "min-h-9 rounded-md border border-input bg-background px-3 py-2 text-sm text-foreground";
export const dialogClass = "rounded-md border border-border bg-card p-4 gap-2";
export const backdropClass = "bg-background/70";
export const tableFrameClass = "border-l border-r border-t border-border";
export const tableBodyClass = "border-l border-r border-border";
export const tableHeadRowClass = "border-b border-border bg-muted";
export const tableRowClass = "border-b border-border";
export const tableHeadTextClass = "flex-1 text-xs font-semibold text-muted-foreground";
export const tableCellTextClass = "flex-1 text-sm text-foreground";
export const tableNumClass = "flex-1 text-right text-sm font-mono text-foreground";
export const mutedClass = "text-sm text-muted-foreground";
export const errorClass = "text-sm text-destructive";

const selectPopupClass = "rounded-md border border-border bg-popover p-1 text-popover-foreground";
const selectItemClass =
  "rounded-md px-2 py-1 text-sm text-popover-foreground focus:bg-accent focus:text-accent-foreground selected:bg-accent";
const selectSearchClass = "mx-1 mb-1 rounded-md border border-input bg-background px-2 py-1 text-sm";

export function ActionButton(props: {
  label: string;
  onPress: () => void;
  variant?: "primary" | "secondary";
  size?: "default" | "compact";
  selected?: boolean;
  disabled?: boolean;
  accessibilityLabel?: string;
}) {
  const primary = props.variant === "primary";
  const compact = props.size === "compact";
  const filled = primary || Boolean(props.selected);
  return (
    <Button
      selected={props.selected}
      disabled={props.disabled}
      accessibilityLabel={props.accessibilityLabel ?? props.label}
      onPress={props.onPress}
      class={`${compact ? "min-h-8 px-3 py-1" : "min-h-9 px-4 py-2"} items-center justify-center rounded-md border ${
        filled
          ? "border-primary bg-primary hover:bg-primary/80 active:bg-primary/90"
          : "border-border bg-card hover:bg-muted active:bg-muted"
      } focus-visible:border-ring disabled:opacity-40`}
    >
      <Text class={`text-sm font-semibold ${filled ? "text-primary-foreground" : "text-foreground"}`}>
        {props.label}
      </Text>
    </Button>
  );
}

export function FieldSelect(props: {
  items: { value: string; title: string }[];
  value: string | null;
  onChange: (value: string | null) => void;
  placeholder?: string;
  accessibilityLabel: string;
  searchable?: boolean;
  searchPlaceholder?: string;
}) {
  return (
    <Select
      class={fieldClass}
      items={props.items}
      value={props.value}
      onChange={({ value }) => props.onChange(value)}
      placeholder={props.placeholder}
      accessibilityLabel={props.accessibilityLabel}
      searchable={props.searchable}
      searchPlaceholder={props.searchPlaceholder}
      searchAccessibilityLabel={props.searchPlaceholder}
      popupClass={selectPopupClass}
      itemClass={selectItemClass}
      searchClass={selectSearchClass}
      empty={<Text class="px-2 py-2 text-sm text-muted-foreground">No match</Text>}
    />
  );
}
