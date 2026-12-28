let count = 0;

export function nextTransferId(): string {
  count += 1;
  return `${Date.now().toString(36)}-${count}`;
}
