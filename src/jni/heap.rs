use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::{Arc, Mutex};

use super::references::{References, current_thread};
use super::signature::JavaType;

pub type Handle = usize;

const OBJECT_BASE: usize = 0x5000_0000;
const MEMBER_BASE: usize = 0x7000_0000;
const STRIDE: usize = 16;
const OBJECTS_BETWEEN_COLLECTIONS: usize = 4096;
const BYTES_BETWEEN_COLLECTIONS: usize = 16 << 20;

#[derive(Clone, Copy, Debug, Default)]
pub enum Value {
    #[default]
    Void,
    Boolean(bool),
    Byte(i8),
    Char(u16),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Object(Handle),
}

impl Value {
    pub fn default_for(kind: JavaType) -> Value {
        match kind {
            JavaType::Void => Value::Void,
            JavaType::Boolean => Value::Boolean(false),
            JavaType::Byte => Value::Byte(0),
            JavaType::Char => Value::Char(0),
            JavaType::Short => Value::Short(0),
            JavaType::Int => Value::Int(0),
            JavaType::Long => Value::Long(0),
            JavaType::Float => Value::Float(0.0),
            JavaType::Double => Value::Double(0.0),
            JavaType::Object => Value::Object(0),
        }
    }

    pub fn as_i64(self) -> i64 {
        match self {
            Value::Boolean(b) => b as i64,
            Value::Byte(v) => v as i64,
            Value::Char(v) => v as i64,
            Value::Short(v) => v as i64,
            Value::Int(v) => v as i64,
            Value::Long(v) => v,
            Value::Float(v) => v as i64,
            Value::Double(v) => v as i64,
            Value::Object(h) => h as i64,
            Value::Void => 0,
        }
    }

    pub fn as_f64(self) -> f64 {
        match self {
            Value::Float(v) => v as f64,
            Value::Double(v) => v,
            other => other.as_i64() as f64,
        }
    }

    pub fn as_handle(self) -> Handle {
        match self {
            Value::Object(h) => h,
            _ => 0,
        }
    }

    pub fn as_bool(self) -> bool {
        self.as_i64() != 0
    }
}

pub enum Array {
    Boolean(Box<[u8]>),
    Byte(Box<[i8]>),
    Char(Box<[u16]>),
    Short(Box<[i16]>),
    Int(Box<[i32]>),
    Long(Box<[i64]>),
    Float(Box<[f32]>),
    Double(Box<[f64]>),
    Object(Vec<Handle>),
}

impl Array {
    pub fn len(&self) -> usize {
        match self {
            Array::Boolean(a) => a.len(),
            Array::Byte(a) => a.len(),
            Array::Char(a) => a.len(),
            Array::Short(a) => a.len(),
            Array::Int(a) => a.len(),
            Array::Long(a) => a.len(),
            Array::Float(a) => a.len(),
            Array::Double(a) => a.len(),
            Array::Object(a) => a.len(),
        }
    }

    pub fn data_pointer(&mut self) -> *mut u8 {
        match self {
            Array::Boolean(a) => a.as_mut_ptr().cast(),
            Array::Byte(a) => a.as_mut_ptr().cast(),
            Array::Char(a) => a.as_mut_ptr().cast(),
            Array::Short(a) => a.as_mut_ptr().cast(),
            Array::Int(a) => a.as_mut_ptr().cast(),
            Array::Long(a) => a.as_mut_ptr().cast(),
            Array::Float(a) => a.as_mut_ptr().cast(),
            Array::Double(a) => a.as_mut_ptr().cast(),
            Array::Object(a) => a.as_mut_ptr().cast(),
        }
    }

    pub fn element_size(&self) -> usize {
        match self {
            Array::Boolean(_) | Array::Byte(_) => 1,
            Array::Char(_) | Array::Short(_) => 2,
            Array::Int(_) | Array::Float(_) => 4,
            Array::Long(_) | Array::Double(_) | Array::Object(_) => 8,
        }
    }
}

pub struct JavaString {
    pub text: String,
    pub utf16: Box<[u16]>,
    pub utf8: CString,
}

impl JavaString {
    pub fn new(text: String) -> JavaString {
        let utf16 = text.encode_utf16().collect::<Vec<_>>().into_boxed_slice();
        let utf8 = CString::new(text.replace('\0', "")).unwrap_or_default();
        JavaString { text, utf16, utf8 }
    }
}

pub enum Body {
    Plain,
    Class(String),
    String(JavaString),
    Array(Array),
    List(Vec<Handle>),
    Map(Vec<(Handle, Handle)>),
    Boxed(Value),
    DirectBuffer { address: usize, capacity: i64 },
}

impl Body {
    fn size(&self) -> usize {
        match self {
            Body::String(s) => s.text.len() + s.utf16.len() * 2 + s.utf8.as_bytes().len(),
            Body::Array(array) => array.len() * array.element_size(),
            _ => 0,
        }
    }
}

pub struct Object {
    pub class: String,
    pub body: Body,
    pub fields: HashMap<String, Value>,
    unreachable_last_time: bool,
}

impl Object {
    fn for_each_reference(&self, mut visit: impl FnMut(Handle)) {
        self.fields.values().for_each(|value| visit(value.as_handle()));
        match &self.body {
            Body::Array(Array::Object(items)) | Body::List(items) => items.iter().copied().for_each(visit),
            Body::Map(entries) => entries.iter().for_each(|&(key, value)| {
                visit(key);
                visit(value);
            }),
            _ => {}
        }
    }
}

#[derive(Clone)]
pub struct Member {
    pub class: String,
    pub name: String,
    pub signature: String,
    pub is_static: bool,
}

#[derive(Default)]
pub struct Heap {
    objects: HashMap<Handle, Object>,
    objects_created: usize,
    objects_since_collection: usize,
    bytes_since_collection: usize,
    pub references: References,
    classes: HashMap<String, Handle>,
    members: Vec<Arc<Member>>,
    member_ids: HashMap<(String, String, String, bool), Handle>,
    pub statics: HashMap<(String, String), Value>,
    pub pending_exception: Option<Handle>,
}

static HEAP: Mutex<Option<Heap>> = Mutex::new(None);

pub fn with_heap<T>(f: impl FnOnce(&mut Heap) -> T) -> T {
    let mut guard = HEAP.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Heap::default))
}

impl Heap {
    pub fn add(&mut self, class: &str, body: Body) -> Handle {
        self.objects_since_collection += 1;
        self.bytes_since_collection += body.size();
        if self.objects_since_collection > OBJECTS_BETWEEN_COLLECTIONS || self.bytes_since_collection > BYTES_BETWEEN_COLLECTIONS {
            self.collect();
        }
        self.objects_created += 1;
        let handle = OBJECT_BASE + self.objects_created * STRIDE;
        self.objects.insert(handle, Object { class: class.to_string(), body, fields: HashMap::new(), unreachable_last_time: false });
        self.local(handle)
    }

    pub fn local(&mut self, handle: Handle) -> Handle {
        if self.objects.get(&handle).is_some_and(|object| !matches!(object.body, Body::Class(_))) {
            self.references.add_local(current_thread(), handle);
        }
        handle
    }

    pub fn hold(&mut self, handle: Handle) -> Handle {
        if self.objects.contains_key(&handle) {
            self.references.hold(handle);
        }
        handle
    }

    fn reachable(&self) -> HashSet<Handle> {
        let statics = self.statics.values().map(|value| value.as_handle());
        let mut pending: Vec<Handle> = self.references.all().chain(self.classes.values().copied()).chain(statics).chain(self.pending_exception).collect();
        let mut reached = HashSet::new();
        while let Some(handle) = pending.pop() {
            if let Some(object) = self.objects.get(&handle)
                && reached.insert(handle)
            {
                object.for_each_reference(|reference| pending.push(reference));
            }
        }
        reached
    }

    pub fn collect(&mut self) {
        self.objects_since_collection = 0;
        self.bytes_since_collection = 0;
        let reachable = self.reachable();
        let before = self.objects.len();
        self.objects.retain(|handle, object| {
            let unreachable = !reachable.contains(handle);
            let keep = !(unreachable && object.unreachable_last_time);
            object.unreachable_last_time = unreachable;
            keep
        });
        if super::tracing() {
            crate::log!("jni: released {} of {before} objects", before - self.objects.len());
        }
    }

    pub fn get(&self, handle: Handle) -> Option<&Object> {
        self.objects.get(&handle)
    }

    pub fn get_mut(&mut self, handle: Handle) -> Option<&mut Object> {
        self.objects.get_mut(&handle)
    }

    pub fn class(&mut self, name: &str) -> Handle {
        let name = name.replace('.', "/");
        if let Some(&handle) = self.classes.get(&name) {
            return handle;
        }
        let handle = self.add("java/lang/Class", Body::Class(name.clone()));
        self.classes.insert(name, handle);
        handle
    }

    pub fn class_name(&self, handle: Handle) -> String {
        match self.get(handle) {
            Some(Object { body: Body::Class(name), .. }) => name.clone(),
            Some(object) => object.class.clone(),
            None => String::from("java/lang/Object"),
        }
    }

    pub fn runtime_class(&self, handle: Handle) -> String {
        self.get(handle).map_or_else(|| String::from("java/lang/Object"), |o| o.class.clone())
    }

    pub fn string(&mut self, text: impl Into<String>) -> Handle {
        self.add("java/lang/String", Body::String(JavaString::new(text.into())))
    }

    pub fn string_text(&self, handle: Handle) -> Option<String> {
        match self.get(handle) {
            Some(Object { body: Body::String(s), .. }) => Some(s.text.clone()),
            _ => None,
        }
    }

    pub fn member(&mut self, member: Member) -> Handle {
        let key = (member.class.clone(), member.name.clone(), member.signature.clone(), member.is_static);
        if let Some(&id) = self.member_ids.get(&key) {
            return id;
        }
        self.members.push(Arc::new(member));
        let id = MEMBER_BASE + self.members.len() * STRIDE;
        self.member_ids.insert(key, id);
        id
    }

    pub fn member_info(&self, id: Handle) -> Option<Arc<Member>> {
        let index = id.checked_sub(MEMBER_BASE + STRIDE)? / STRIDE;
        self.members.get(index).cloned()
    }

    pub fn classes_seen(&self) -> usize {
        self.classes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_twice(heap: &mut Heap) {
        heap.collect();
        heap.collect();
    }

    #[test]
    fn released_objects_do_not_pile_up() {
        let mut heap = Heap::default();
        for _ in 0..200_000 {
            let text = heap.string("telemetry");
            heap.references.delete_local(current_thread(), text);
        }
        assert!(heap.objects.len() <= 2 * OBJECTS_BETWEEN_COLLECTIONS + 2);
    }

    #[test]
    fn large_arrays_are_released_before_many_objects_exist() {
        let mut heap = Heap::default();
        for _ in 0..200 {
            let array = heap.add("[B", Body::Array(Array::Byte(vec![0; 1 << 20].into_boxed_slice())));
            heap.references.delete_local(current_thread(), array);
        }
        assert!(heap.objects.len() < 40);
    }

    #[test]
    fn a_returning_call_releases_what_it_created_except_held_objects() {
        let mut heap = Heap::default();
        let thread = current_thread();
        let outer = heap.string("outer");
        heap.references.push_frame(thread);
        let (temporary, global) = (heap.string("temporary"), heap.string("global"));
        heap.hold(global);
        heap.hold(global);
        heap.references.delete_local(thread, outer);
        heap.references.pop_frame(thread);
        heap.references.release(global);
        collect_twice(&mut heap);
        assert!(heap.get(outer).is_some() && heap.get(temporary).is_none() && heap.get(global).is_some());
        heap.references.release(global);
        collect_twice(&mut heap);
        assert!(heap.get(global).is_none());
    }

    #[test]
    fn objects_live_as_long_as_something_refers_to_them() {
        let mut heap = Heap::default();
        let thread = current_thread();
        let (text, item, key, value) = (heap.string("text"), heap.string("item"), heap.string("key"), heap.string("value"));
        let list = heap.add("java/util/ArrayList", Body::List(vec![item]));
        let map = heap.add("java/util/HashMap", Body::Map(vec![(key, value)]));
        let owner = heap.add("Owner", Body::Plain);
        let fields = &mut heap.get_mut(owner).unwrap().fields;
        fields.extend([("text".to_string(), Value::Object(text)), ("list".to_string(), Value::Object(list)), ("map".to_string(), Value::Object(map))]);
        fields.insert("itself".to_string(), Value::Object(owner));
        let class = heap.class("Owner");
        heap.hold(owner);
        heap.references.forget_thread(thread);
        collect_twice(&mut heap);
        assert!([owner, text, list, item, map, key, value, class].iter().all(|&handle| heap.get(handle).is_some()));
        heap.references.release(owner);
        collect_twice(&mut heap);
        assert_eq!(heap.objects.len(), 1);
        assert_eq!(heap.class("Owner"), class);
    }

    #[test]
    fn a_stale_handle_never_names_a_newer_object() {
        let mut heap = Heap::default();
        let old = heap.string("old");
        heap.references.forget_thread(current_thread());
        collect_twice(&mut heap);
        let new = heap.string("new");
        assert!(old != new && heap.get(old).is_none());
    }
}
