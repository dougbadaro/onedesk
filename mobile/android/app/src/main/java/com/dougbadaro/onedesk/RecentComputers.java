package com.dougbadaro.onedesk;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

final class RecentComputers {
    static final class Computer {
        final String id, name, invite;

        Computer(String id, String name, String invite) {
            this.id = id;
            this.name = name;
            this.invite = invite;
        }
    }

    private final List<Computer> entries = new ArrayList<>();

    static RecentComputers read(String records, String legacyInvite) throws JSONException {
        RecentComputers recent = new RecentComputers();
        if (records != null) {
            JSONArray json = new JSONArray(records);
            for (int index = 0; index < json.length(); index++) {
                JSONObject item = json.getJSONObject(index);
                Computer device = computer(item.getString("invite"), item.getString("name"));
                recent.entries.add(device);
            }
        } else if (legacyInvite != null) {
            recent.remember(legacyInvite);
        }
        return recent;
    }

    String write() throws JSONException {
        JSONArray json = new JSONArray();
        for (Computer device : entries) {
            json.put(new JSONObject().put("name", device.name).put("invite", device.invite));
        }
        return json.toString();
    }

    List<Computer> list() { return new ArrayList<>(entries); }

    Computer find(String id) {
        for (Computer device : entries) if (device.id.equals(id)) return device;
        return null;
    }

    void remember(String invite) throws JSONException {
        Computer fresh = computer(invite, "");
        Computer existing = find(fresh.id);
        entries.remove(existing);
        entries.add(0, existing == null ? fresh : new Computer(fresh.id, existing.name, fresh.invite));
    }

    boolean rename(String id, String name) {
        Computer existing = find(id);
        String cleaned = name.trim();
        if (existing == null || cleaned.isEmpty() || cleaned.codePointCount(0, cleaned.length()) > 60) {
            return false;
        }
        entries.set(entries.indexOf(existing), new Computer(existing.id, cleaned, existing.invite));
        return true;
    }

    boolean forget(String id) {
        return entries.remove(find(id));
    }

    private static Computer computer(String invite, String name) throws JSONException {
        String compact = invite.replaceAll("[\\s\\p{Z}]+", "");
        String[] fields = compact.split("\\|", 3);
        if (fields.length != 3 || fields[1].isEmpty()) throw new JSONException("Convite inválido");
        String id = fields[1];
        String title = name.isEmpty() ? "Computador " + id.substring(0, Math.min(10, id.length())) : name;
        return new Computer(id, title, compact);
    }
}
