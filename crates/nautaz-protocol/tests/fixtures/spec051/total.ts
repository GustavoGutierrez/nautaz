export function total(items) {
  let sum = 0;
  for (const item of items) {
    sum += price(item);
  }
  return sum;
}
function price(item) {
  if (!item.price) throw new Error("no price");
  return item.price;
}
