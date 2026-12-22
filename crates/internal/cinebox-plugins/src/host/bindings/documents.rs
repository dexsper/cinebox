//! Parsed pages and feeds.

use rquickjs::class::{OwnedBorrow, Trace};
use rquickjs::function::Func;
use rquickjs::{Class, Ctx, JsLifetime, Object, Result};

use super::{OrNull, shared, thrown, to_lists};
use crate::host::html::{Page, Step};
use crate::host::xml;

#[derive(Trace, JsLifetime)]
#[rquickjs::class]
struct PageHandle {
    // Freed when JavaScript drops the last element of the page.
    #[qjs(skip_trace)]
    page: Page,
}

type Held<'js> = OwnedBorrow<'js, PageHandle>;

fn parse_html<'js>(ctx: &Ctx<'js>, text: &str) -> Result<Class<'js, PageHandle>> {
    let page = thrown(ctx, Page::parse(text, &shared(ctx)?.live))?;
    Class::instance(ctx.clone(), PageHandle { page })
}

fn add_search<'js>(elements: &Object<'js>) -> Result<()> {
    let select_all = |ctx: Ctx<'js>, held: Held<'js>, number: u32, selector: String| {
        thrown(&ctx, held.page.select_all(number, &selector))
    };
    elements.set("selectAll", Func::from(select_all))?;

    let select_first = |ctx: Ctx<'js>, held: Held<'js>, number: u32, selector: String| {
        thrown(&ctx, held.page.select_first(number, &selector)).map(OrNull)
    };
    elements.set("selectFirst", Func::from(select_first))?;

    let closest = |ctx: Ctx<'js>, held: Held<'js>, number: u32, selector: String| {
        thrown(&ctx, held.page.closest(number, &selector)).map(OrNull)
    };
    elements.set("closest", Func::from(closest))
}

fn add_neighbours<'js>(elements: &Object<'js>) -> Result<()> {
    let parent = |held: Held<'js>, number: u32| OrNull(held.page.step(number, Step::Parent));
    let next = |held: Held<'js>, number: u32| OrNull(held.page.step(number, Step::Next));
    let previous = |held: Held<'js>, number: u32| OrNull(held.page.step(number, Step::Previous));

    elements.set("parent", Func::from(parent))?;
    elements.set("next", Func::from(next))?;
    elements.set("previous", Func::from(previous))?;
    elements.set("children", Func::from(|held: Held<'js>, number: u32| held.page.children(number)))?;

    Ok(())
}

fn add_contents<'js>(elements: &Object<'js>) -> Result<()> {
    let attribute = |held: Held<'js>, number: u32, name: String| OrNull(held.page.attribute(number, &name));
    let attributes = |held: Held<'js>, number: u32| to_lists(held.page.attributes(number));

    elements.set("attribute", Func::from(attribute))?;
    elements.set("attributes", Func::from(attributes))?;
    elements.set("name", Func::from(|held: Held<'js>, number: u32| OrNull(held.page.name(number))))?;
    elements.set("text", Func::from(|held: Held<'js>, number: u32| held.page.text(number)))?;
    elements.set("innerHtml", Func::from(|held: Held<'js>, number: u32| held.page.inner_html(number)))?;
    elements.set("outerHtml", Func::from(|held: Held<'js>, number: u32| held.page.outer_html(number)))?;

    Ok(())
}

/// Functions of `elements` take a page and the number of its element.
pub(super) fn add<'js>(native: &Object<'js>) -> Result<()> {
    let elements = Object::new(native.ctx().clone())?;
    add_search(&elements)?;
    add_neighbours(&elements)?;
    add_contents(&elements)?;

    native.set("elements", elements)?;
    native.set("parseHtml", Func::from(|ctx: Ctx<'js>, text: String| parse_html(&ctx, &text)))?;
    native.set("parseXml", Func::from(|ctx: Ctx<'js>, text: String| thrown(&ctx, xml::to_json(&text))))?;

    Ok(())
}
