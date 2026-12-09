use json_event_parser::{JsonEvent, ReaderJsonParser};
use oxrdf::{Literal, NamedNode, Triple};
use serde_json::Value;
use slug::slugify;
use std::io;
use std::io::{BufRead, BufReader, Cursor, Read};

use super::{ParseItem, csv2rdf::hash_string};

pub struct JsonRdfParser<R: Read> {
    reader: ReaderJsonParser<R>,
    prop_path: Vec<String>,
    obj_path: Vec<(NamedNode, usize)>,
    pub obj_count: usize,
    file_hash: String,
    array_depth: usize,
    prefix: String,
}

impl<R: Read> JsonRdfParser<R> {
    pub fn for_reader(reader: R, file_base: String, prefix: String) -> Self {
        Self {
            reader: ReaderJsonParser::new(reader),
            prop_path: Vec::new(),
            obj_path: Vec::new(),
            obj_count: 0,
            array_depth: 0,
            file_hash: hash_string(&file_base),
            prefix,
        }
    }

    pub fn for_reader_continue(reader: R, file_hash: String, obj_count: usize, prefix: String) -> Self {
        Self {
            reader: ReaderJsonParser::new(reader),
            prop_path: Vec::new(),
            obj_path: Vec::new(),
            obj_count,
            array_depth: 0,
            file_hash,
            prefix,
        }
    }
}

impl<R: Read> JsonRdfParser<R> {
    pub fn parse<F>(&mut self, mut f: F) -> io::Result<()>
    where
        F: FnMut(ParseItem),
    {
        let sufix = format!("urn:json:{}#",self.file_hash);
        f(ParseItem::Prefix(self.prefix.clone(), sufix));
        let sufix = format!("urn:jsonp:{}#",self.file_hash);
        f(ParseItem::Prefix(self.prefix.clone()+"p", sufix));
        let sufix = format!("urn:jsont:{}#",self.file_hash);
        f(ParseItem::Prefix(self.prefix.clone()+"t", sufix));
        loop {
            let event = self.reader.parse_next();
            match event {
                Ok(event) => match event {
                    JsonEvent::Eof => break,
                    JsonEvent::StartObject => {
                        let obj_iri =
                            NamedNode::new_unchecked(format!("urn:json:{}#{}", self.file_hash, self.obj_count));
                        let mut type_iri = format!("urn:jsont:{}#", self.file_hash);
                        if self.prop_path.len() > 0 {
                            for (c, path) in self.prop_path.iter().enumerate() {
                                if c>0 {
                                    type_iri.push(':');
                                }
                                type_iri.push_str(path);
                            }
                        } else {
                            type_iri.push_str("root");
                        }
                        self.obj_count += 1;
                        f(ParseItem::Triple(Ok(Triple::new(
                            obj_iri.clone(),
                            oxrdf::vocab::rdf::TYPE,
                            NamedNode::new_unchecked(&type_iri),
                        ))));
                        if let Some(parent_obj) = self.obj_path.last()
                            && let Some(prop) = self.prop_path.last() {
                                let prop_pred =
                                    NamedNode::new_unchecked(format!("urn:jsonp:{}#{}", self.file_hash, prop));
                                f(ParseItem::Triple(Ok(Triple::new(
                                    obj_iri.clone(),
                                    prop_pred,
                                    parent_obj.0.clone(),
                                ))));
                            }
                        self.obj_path.push((obj_iri, self.array_depth));
                        self.array_depth = 0;
                    }
                    JsonEvent::EndObject => {
                        if let Some(last_obj) = self.obj_path.pop() {
                            self.array_depth = last_obj.1;
                        }
                        if self.array_depth == 0 && !self.prop_path.is_empty() {
                            let _ = self.prop_path.pop();
                        }
                    }
                    JsonEvent::StartArray => self.array_depth += 1,
                    JsonEvent::EndArray => {
                        self.array_depth -= 1;
                        if !self.prop_path.is_empty() {
                            let _ = self.prop_path.pop();
                        }
                    }
                    JsonEvent::ObjectKey(k) => {
                        self.prop_path.push(slugify(k.as_ref()));
                    }
                    JsonEvent::Null => {
                        if self.array_depth == 0 && !self.prop_path.is_empty() {
                            let _ = self.prop_path.pop();
                        }
                    }
                    JsonEvent::String(v) => {
                        if !v.is_empty()
                            && let Some(obj_iri) = self.obj_path.last()
                                && let Some(prop) = self.prop_path.last() {
                                    let prop_pred =
                                        NamedNode::new_unchecked(format!("urn:jsonp:{}#{}", self.file_hash, prop));
                                    f(ParseItem::Triple(Ok(Triple::new(
                                        obj_iri.0.clone(),
                                        prop_pred,
                                        Literal::new_simple_literal(v),
                                    ))));
                                }
                        if self.array_depth == 0 && !self.prop_path.is_empty() {
                            let _ = self.prop_path.pop();
                        }
                    }
                    JsonEvent::Number(v) => {
                        if let Some(obj_iri) = self.obj_path.last()
                            && let Some(prop) = self.prop_path.last() {
                                let prop_pred =
                                    NamedNode::new_unchecked(format!("urn:jsonp:{}#{}", self.file_hash, prop));
                                let v_str: &str = v.as_ref();
                                let value: Result<Value, _> = serde_json::from_str(v_str);
                                if let Ok(Value::Number(n)) = value {
                                    if n.is_i64() {
                                        f(ParseItem::Triple(Ok(Triple::new(
                                            obj_iri.0.clone(),
                                            prop_pred,
                                            Literal::from(n.as_i64().unwrap()),
                                        ))));
                                    } else if n.is_u64() {
                                        f(ParseItem::Triple(Ok(Triple::new(
                                            obj_iri.0.clone(),
                                            prop_pred,
                                            Literal::from(n.as_u64().unwrap()),
                                        ))));
                                    } else if n.is_f64() {
                                        f(ParseItem::Triple(Ok(Triple::new(
                                            obj_iri.0.clone(),
                                            prop_pred,
                                            Literal::from(n.as_f64().unwrap()),
                                        ))));
                                    }
                                } else {
                                    f(ParseItem::Triple(Ok(Triple::new(
                                        obj_iri.0.clone(),
                                        prop_pred,
                                        Literal::new_simple_literal(v),
                                    ))));
                                }
                            }
                        if self.array_depth == 0 && !self.prop_path.is_empty() {
                            let _ = self.prop_path.pop();
                        }
                    }
                    JsonEvent::Boolean(v) => {
                        if let Some(obj_iri) = self.obj_path.last()
                            && let Some(prop) = self.prop_path.last() {
                                let prop_pred =
                                    NamedNode::new_unchecked(format!("urn:jsonp:{}#{}", self.file_hash, prop));
                                f(ParseItem::Triple(Ok(Triple::new(
                                    obj_iri.0.clone(),
                                    prop_pred,
                                    Literal::from(v),
                                ))));
                            }
                        if self.array_depth == 0 && !self.prop_path.is_empty() {
                            let _ = self.prop_path.pop();
                        }
                    }
                },
                Err(err) => return Err(io::Error::other(err)),
            }
        }
        Ok(())
    }
}

pub struct NdJsonRdfParser<R: Read> {
    buffer: BufReader<R>,
    file_hash: String,
    prefix: String,
}

impl<R: Read> NdJsonRdfParser<R> {
    pub fn for_reader(reader: R, file_base: String, prefix: String) -> Self {
        Self {
            buffer: BufReader::new(reader),
            file_hash: hash_string(&file_base),
            prefix,
        }
    }

    pub fn parse<F>(&mut self, mut f: F) -> io::Result<()>
    where
        F: FnMut(ParseItem),
    {
        let mut count: usize = 0;
        loop {
            let mut line = String::new();
            let n = self.buffer.read_line(&mut line)?;
            if n == 0 {
                break;
            }
            let cursor = Cursor::new(line);
            let mut json_parser = JsonRdfParser::for_reader_continue(cursor, self.file_hash.clone(), count, self.prefix.clone());
            json_parser.parse(&mut f)?;
            count = json_parser.obj_count;
        }
        Ok(())
    }
}
