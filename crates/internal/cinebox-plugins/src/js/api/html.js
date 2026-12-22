import { native } from "cinebox:native";

class HtmlElement {
  #page;
  #number;

  constructor(page, number) {
    this.#page = page;
    this.#number = number;
  }

  #wrap(number) {
    return number === null ? null : new HtmlElement(this.#page, number);
  }

  get tagName() {
    return native.elements.name(this.#page, this.#number);
  }

  get id() {
    return this.getAttribute("id") ?? "";
  }

  get className() {
    return this.getAttribute("class") ?? "";
  }

  get attributes() {
    return Object.fromEntries(native.elements.attributes(this.#page, this.#number));
  }

  get textContent() {
    return native.elements.text(this.#page, this.#number);
  }

  get innerHTML() {
    return native.elements.innerHtml(this.#page, this.#number);
  }

  get outerHTML() {
    return native.elements.outerHtml(this.#page, this.#number);
  }

  get children() {
    const numbers = native.elements.children(this.#page, this.#number);
    return numbers.map((number) => this.#wrap(number));
  }

  get parentElement() {
    return this.#wrap(native.elements.parent(this.#page, this.#number));
  }

  get nextElementSibling() {
    return this.#wrap(native.elements.next(this.#page, this.#number));
  }

  get previousElementSibling() {
    return this.#wrap(native.elements.previous(this.#page, this.#number));
  }

  getAttribute(name) {
    return native.elements.attribute(this.#page, this.#number, String(name).toLowerCase());
  }

  hasAttribute(name) {
    return this.getAttribute(name) !== null;
  }

  querySelector(selector) {
    return this.#wrap(native.elements.selectFirst(this.#page, this.#number, String(selector)));
  }

  querySelectorAll(selector) {
    const numbers = native.elements.selectAll(this.#page, this.#number, String(selector));
    return numbers.map((number) => this.#wrap(number));
  }

  closest(selector) {
    return this.#wrap(native.elements.closest(this.#page, this.#number, String(selector)));
  }

  matches(selector) {
    return native.elements.closest(this.#page, this.#number, String(selector)) === this.#number;
  }
}

/** Returns the `<html>` element of a page. */
export function parseHtml(text) {
  return new HtmlElement(native.parseHtml(String(text)), 0);
}
