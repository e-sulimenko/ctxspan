import { leaf } from './leaf';

export function deepCaller() {
  return leaf();
}

export function deepHandler() {
  return deepCaller();
}
