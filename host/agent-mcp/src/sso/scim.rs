use super::*;

impl Directory {
    // A managed group stays authoritative after deletion. A stale JWT cannot restore it.
    pub fn grants(
        &self,
        policy: &Policy,
        issuer: &str,
        sub: &str,
        mut claims: Set<String>,
    ) -> Set<String> {
        claims.retain(|g| !self.managed.contains(g));
        if policy
            .scim_issuer
            .as_deref()
            .is_some_and(|source| source != issuer)
        {
            return claims;
        }
        if let Some((id, _)) = self.users.iter().find(|(_, u)| u["externalId"] == sub) {
            for g in self.groups.values() {
                if g["members"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|m| m["value"] == id.as_str())
                {
                    claims.insert(g["displayName"].as_str().unwrap().into());
                }
            }
        }
        claims
    }
    fn apply(&mut self, r: &Req) -> Result<(u16, Value)> {
        let path = r.path.strip_prefix("/scim/v2/").ok_or("not_found")?;
        let (kind, id) = path.split_once('/').unwrap_or((path, ""));
        let user = match kind {
            "Users" => true,
            "Groups" => false,
            _ => return Err("not_found"),
        };
        let rows = if user { &self.users } else { &self.groups };
        let method = r.method.as_str();
        if method == "GET" && id.is_empty() {
            let filter = if let Some(s) = r.query.get("filter") {
                let (key, val) = s.split_once(" eq ").ok_or("filter")?;
                require(
                    matches!(key, "userName" | "externalId" | "displayName"),
                    "filter",
                )?;
                Some((
                    key,
                    serde_json::from_str::<String>(val).map_err(|_| "filter")?,
                ))
            } else {
                None
            };
            let items: Vec<_> = rows
                .values()
                .filter(|v| filter.as_ref().is_none_or(|(k, x)| v[*k] == *x))
                .collect();
            return Ok((
                200,
                json!({"schemas":["urn:ietf:params:scim:api:messages:2.0:ListResponse"],"totalResults":items.len(),"startIndex":1,"itemsPerPage":items.len(),"Resources":items}),
            ));
        }
        let create = method == "POST";
        require(create == id.is_empty(), "method")?;
        let id = if create { random()? } else { id.to_string() };
        let old = if create {
            Value::Null
        } else {
            rows.get(&id).ok_or("not_found")?.clone()
        };
        if method == "GET" {
            return Ok((200, old));
        }
        if method == "DELETE" {
            if user {
                self.suspended.insert(string(&old, "externalId")?.into());
                self.users.remove(&id);
                for g in self.groups.values_mut() {
                    g["members"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|m| m["value"] != id)
                }
            } else {
                self.groups.remove(&id);
            }
            return Ok((204, Value::Null));
        }
        let body = r.json().map_err(|_| "json")?;
        let mut v = match method {
            "PUT" | "POST" => body,
            "PATCH" => patch(old.clone(), body, user)?,
            _ => return Err("method"),
        };
        let obj = v.as_object_mut().ok_or("resource")?;
        obj.retain(|k, _| !k.eq_ignore_ascii_case("password"));
        v["id"] = json!(id);
        let key = if user { "userName" } else { "displayName" };
        let name = string(&v, key)?;
        require(
            !rows.iter().any(|(k, x)| {
                k != &id
                    && (x[key] == name
                        || (!v["externalId"].is_null() && x["externalId"] == v["externalId"]))
            }),
            "conflict",
        )?;
        if user {
            let sub = string(&v, "externalId")?.to_owned();
            require(create || old["externalId"] == sub, "immutable")?;
            if v.get("active").is_none() {
                v["active"] = json!(if create { true } else { old["active"] == true })
            }
            if v["active"].as_bool().ok_or("active")? {
                self.suspended.remove(&sub);
            } else {
                self.suspended.insert(sub);
            }
            v["schemas"] = json!(["urn:ietf:params:scim:schemas:core:2.0:User"]);
            self.users.insert(id, v.clone());
        } else {
            self.managed.insert(name.into());
            if v.get("members").is_none() {
                v["members"] = json!([])
            }
            for m in v["members"].as_array().ok_or("members")? {
                require(self.users.contains_key(string(m, "value")?), "member")?
            }
            v["schemas"] = json!(["urn:ietf:params:scim:schemas:core:2.0:Group"]);
            self.groups.insert(id, v.clone());
        }
        Ok((if create { 201 } else { 200 }, v))
    }
}

fn patch(mut v: Value, b: Value, user: bool) -> Result<Value> {
    for op in b["Operations"].as_array().ok_or("operations")? {
        let verb = string(op, "op")?.to_ascii_lowercase();
        let path = op["path"].as_str().unwrap_or("");
        let value = &op["value"];
        if !user && verb == "remove" {
            let members = v["members"].as_array_mut().ok_or("members")?;
            if path == "members" {
                if value.is_null() {
                    members.clear()
                } else {
                    for x in value.as_array().ok_or("members")? {
                        let id = string(x, "value")?;
                        members.retain(|m| m["value"] != id)
                    }
                }
            } else {
                let id = path
                    .strip_prefix("members[value eq ")
                    .and_then(|s| s.strip_suffix(']'))
                    .ok_or("path")?;
                let id: String = serde_json::from_str(id).map_err(|_| "path")?;
                members.retain(|m| m["value"] != id);
            }
            continue;
        }
        require(matches!(verb.as_str(), "replace" | "add"), "op")?;
        let fields = if path.is_empty() {
            value.clone()
        } else {
            json!({(path):value})
        };
        for (k, x) in fields.as_object().ok_or("fields")? {
            require(
                if user {
                    matches!(k.as_str(), "active" | "userName" | "displayName")
                } else {
                    matches!(k.as_str(), "members" | "displayName")
                },
                "path",
            )?;
            if k == "members" && verb == "add" {
                v[k].as_array_mut()
                    .ok_or("members")?
                    .extend(x.as_array().ok_or("members")?.clone())
            } else {
                v[k] = x.clone()
            }
        }
    }
    Ok(v)
}

// r[impl app.agent-mcp.scim]
pub fn serve(dir: &Path, p: &Policy, r: &Req) -> Result<(u16, Value)> {
    let bearer = r
        .header("authorization")
        .and_then(|s| s.strip_prefix("Bearer "))
        .ok_or("unauthorized")?;
    require(
        bearer.len() >= 32 && hash(bearer) == p.scim_sha256,
        "unauthorized",
    )?;
    transaction(dir, p, |l| {
        let mut next = l.directory.clone();
        let out = next.apply(r)?;
        if r.method != "GET" {
            let mut revoked = vec![];
            for (id, s) in &l.sessions {
                if next.suspended.contains(&s.external_id)
                    || (next.managed.contains(&s.group)
                        && !next
                            .grants(p, &s.issuer, &s.external_id, Set::new())
                            .contains(&s.group))
                {
                    revoked.push(id.clone())
                }
            }
            for id in revoked {
                l.revoke(&id)?
            }
            l.directory = next;
            l.log("scim", json!([r.method, r.path]));
        }
        Ok(out)
    })
}
