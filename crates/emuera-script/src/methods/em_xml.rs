use emuera_core::EmueraError;
use emuera_data::em_ext::EmXmlDoc;
use crate::{ast::Expr, eval::{eval_expr, eval_str}, value::{EvalContext, Value, ValueType}, var_eval::{eval_var_indices, get_var_str_at, set_var_str_at}};
use super::{id::BuiltinMethodId as M, check_min_max, optional_arg, require_arg};
use super::em_args::{arg, array, code, int_arg, str_arg, write_strings};

fn by_name(id: M) -> bool {
    id.canonical_name().ends_with("_BYNAME")
}

fn add_node_attributes(args: &[Option<Expr>]) -> bool {
    arg(args, 3).is_some_and(|expr| expr.value_type() == ValueType::Str)
}

pub(super) fn check_args(id: M, name: &str, args: &[Option<Expr>]) -> Result<(), EmueraError> {
    use ValueType::{Int, Str};
    let (min, max) = match id {
        M::XmlDocument => (2, 2),
        M::XmlRelease | M::XmlExist | M::XmlToStr => (1, 1),
        M::XmlGet | M::XmlGetByName => (2, 4),
        M::XmlSet | M::XmlSetByName => (3, 5),
        M::XmlAddNode | M::XmlAddNodeByName if add_node_attributes(args) => (5, 7),
        M::XmlAddNode | M::XmlAddNodeByName => (3, 5),
        M::XmlAddAttribute | M::XmlAddAttributeByName => (3, 6),
        M::XmlReplace => (2, 4),
        M::XmlReplaceByName => (3, 4),
        _ => (2, 3),
    };
    check_min_max(name, args, min, max)?;
    let target = arg(args, 0).ok_or_else(|| code("Missing XML target"))?;
    let direct = matches!(id, M::XmlDocument | M::XmlRelease | M::XmlExist | M::XmlToStr | M::XmlGet)
        || (id == M::XmlReplace && args.len() == 2);
    if by_name(id) {
        require_arg(name, args, 0, Str)?;
    } else if !direct && target.value_type() == Str && !matches!(target, Expr::Var(v) if super::em_args::writable(v) && !v.is_no_arg) {
        return Err(code("Expected a writable XML string variable"));
    }
    if max == 1 {
        return Ok(());
    }
    require_arg(name, args, 1, Str)?;
    let options = match id {
        M::XmlGet | M::XmlGetByName => {
            if arg(args, 2).is_some_and(|expr| expr.value_type() == Str) {
                array(arg(args, 2), Some(Str), true)?;
            } else {
                optional_arg(name, args, 2, Int)?;
            }
            3
        }
        M::XmlAddAttribute | M::XmlAddAttributeByName => {
            require_arg(name, args, 2, Str)?;
            optional_arg(name, args, 3, Str)?;
            4
        }
        _ => {
            if args.len() >= 3 && !matches!(id, M::XmlRemoveNode | M::XmlRemoveNodeByName | M::XmlRemoveAttribute | M::XmlRemoveAttributeByName) {
                require_arg(name, args, 2, Str)?;
                if add_node_attributes(args) && matches!(id, M::XmlAddNode | M::XmlAddNodeByName) {
                    require_arg(name, args, 4, Str)?;
                    5
                } else { 3 }
            } else { 2 }
        }
    };
    for i in options..args.len() {
        optional_arg(name, args, i, Int)?;
    }
    Ok(())
}

fn key(value: Value) -> String {
    match value {
        Value::Int(id) => id.to_string(),
        Value::Str(name) => name,
    }
}

/// Scripts read the same XML strings over and over (eraFL: 93% of 4000 XML_GET calls on a
/// string re-read one of the last eight distinct strings), and parsing is a pure function of
/// the text, so read-only lookups share recent parses.
fn parsed_string_target(xml: &str) -> Result<std::rc::Rc<EmXmlDoc>, EmueraError> {
    use std::{cell::RefCell, rc::Rc};
    const ENTRIES: usize = 8;
    const MAX_CACHED_LEN: usize = 64 * 1024;
    thread_local! {
        static RECENT: RefCell<Vec<(Box<str>, Rc<EmXmlDoc>)>> = const { RefCell::new(Vec::new()) };
    }
    if xml.len() > MAX_CACHED_LEN {
        return Ok(Rc::new(EmXmlDoc::parse(xml).map_err(code)?));
    }
    RECENT.with_borrow_mut(|recent| {
        if let Some(index) = recent.iter().position(|(text, _)| &**text == xml) {
            let entry = recent.remove(index);
            let doc = Rc::clone(&entry.1);
            recent.insert(0, entry);
            return Ok(doc);
        }
        let doc = Rc::new(EmXmlDoc::parse(xml).map_err(code)?);
        recent.truncate(ENTRIES - 1);
        recent.insert(0, (xml.into(), Rc::clone(&doc)));
        Ok(doc)
    })
}

pub(super) fn eval(id: M, args: &[Option<Expr>], ctx: &mut EvalContext<'_>) -> Result<Value, EmueraError> {
    let target = arg(args, 0).expect("checked");
    if matches!(id, M::XmlDocument | M::XmlExist | M::XmlRelease | M::XmlToStr)
        || (id == M::XmlReplace && args.len() == 2)
    {
        let name = key(eval_expr(target, ctx)?);
        let content = arg(args, 1).map(|expr| eval_str(expr, ctx)).transpose()?;
        let docs = &mut ctx.vars.as_mut()?.em_ext.xmls;
        return Ok(match id {
            M::XmlDocument => match docs.entry(name) {
                std::collections::hash_map::Entry::Occupied(_) => Value::Int(0),
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(EmXmlDoc::parse(&content.unwrap_or_default()).map_err(code)?);
                    Value::Int(1)
                }
            },
            M::XmlExist => Value::Int(i64::from(docs.contains_key(&name))),
            M::XmlRelease => { docs.remove(&name); Value::Int(1) }
            M::XmlToStr => Value::Str(docs.get(&name).map_or_else(String::new, |d| d.outer_xml((0, None)))),
            _ => match docs.get_mut(&name) {
                Some(doc) => Value::Int(doc.replace_root(&content.unwrap_or_default()).map_err(code)? as i64),
                None => Value::Int(-1),
            },
        });
    }

    let getter = matches!(id, M::XmlGet | M::XmlGetByName);
    let string_target = !by_name(id) && target.value_type() == ValueType::Str;
    let reference = if string_target && !getter {
        let Expr::Var(var) = target else { return Err(code("Expected a writable XML string variable")); };
        Some((var, eval_var_indices(var, ctx)?.to_vec()))
    } else { None };
    let value = if let Some((var, indices)) = &reference {
        get_var_str_at(var, indices, ctx)?
    } else { key(eval_expr(target, ctx)?) };
    let xpath = str_arg(args, 1, ctx)?;
    if getter {
        if !string_target && !ctx.vars.em_ext.xmls.contains_key(&value) {
            return Ok(Value::Int(-1));
        }
        let out = arg(args, 2).filter(|e| e.value_type() == ValueType::Str);
        let output = out.is_some() || int_arg(args, 2, 0, ctx)? != 0;
        let output_type = int_arg(args, 3, 0, ctx)?;
        let temporary;
        let doc = if string_target {
            temporary = parsed_string_target(&value)?;
            &*temporary
        } else {
            let Some(doc) = ctx.vars.em_ext.xmls.get(&value) else { return Ok(Value::Int(-1)); };
            doc
        };
        let matches = doc.select(&xpath).map_err(code)?;
        let count = matches.len() as i64;
        if output {
            let formatted = matches.into_iter().map(|node| match output_type {
                1 => doc.inner_text(node),
                2 => doc.inner_xml(node),
                3 => doc.outer_xml(node),
                4 => doc.node_name(node),
                _ => doc.node_value(node).unwrap_or_default(),
            }).collect::<Vec<_>>();
            if let Some(out) = out {
                write_strings(array(Some(out), Some(ValueType::Str), true)?, formatted, ctx)?;
            } else {
                ctx.vars.as_mut()?.set_results_x(&formatted);
            }
        }
        return Ok(Value::Int(count));
    }

    if !string_target && !ctx.vars.em_ext.xmls.contains_key(&value) {
        return Ok(Value::Int(-1));
    }
    let text = if arg(args, 2).is_some_and(|e| e.value_type() == ValueType::Str) { str_arg(args, 2, ctx)? } else { String::new() };
    let (option, attrs, attr_value) = match id {
        M::XmlAddNode | M::XmlAddNodeByName if add_node_attributes(args) => {
            (5, vec![(str_arg(args, 3, ctx)?, str_arg(args, 4, ctx)?)], String::new())
        }
        M::XmlAddAttribute | M::XmlAddAttributeByName => {
            let value = arg(args, 3).map(|_| str_arg(args, 3, ctx)).transpose()?.unwrap_or_default();
            (4, Vec::new(), value)
        }
        M::XmlRemoveNode | M::XmlRemoveNodeByName | M::XmlRemoveAttribute | M::XmlRemoveAttributeByName => (2, Vec::new(), String::new()),
        _ => (3, Vec::new(), String::new()),
    };
    let first = int_arg(args, option, 0, ctx)?;
    let second = int_arg(args, option + 1, 0, ctx)?;
    let mut temporary = None;
    let doc = if string_target {
        temporary.insert(EmXmlDoc::parse(&value).map_err(code)?)
    } else {
        let Some(doc) = ctx.vars.as_mut()?.em_ext.xmls.get_mut(&value) else { return Ok(Value::Int(-1)); };
        doc
    };
    let (count, all) = match id {
        M::XmlSet | M::XmlSetByName => (doc.set(&xpath, first != 0, second, &text), first),
        M::XmlAddNode | M::XmlAddNodeByName => (doc.add_node(&xpath, second != 0, first, &text, &attrs), second),
        M::XmlRemoveNode | M::XmlRemoveNodeByName => (doc.remove_node(&xpath, first != 0), first),
        M::XmlReplace | M::XmlReplaceByName => (doc.replace_xpath(&xpath, &text, first != 0), first),
        M::XmlAddAttribute | M::XmlAddAttributeByName => (doc.add_attribute(&xpath, second != 0, first, &text, &attr_value), second),
        M::XmlRemoveAttribute | M::XmlRemoveAttributeByName => (doc.remove_attribute(&xpath, first != 0), first),
        _ => unreachable!(),
    };
    let count = count.map_err(code)?;
    if let Some((var, indices)) = reference
        && count != 0 && (count == 1 || all != 0)
    {
        let xml = doc.outer_xml((0, None));
        set_var_str_at(var, &indices, xml, ctx)?;
    }
    Ok(Value::Int(count as i64))
}
