export interface paths {
    "/v1/commands/access.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/access.issue": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["issue_access"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/access.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["list_access"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/access.replace": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["replace_access"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/access.revoke": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["revoke"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/archive.upload.abort": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["archive_upload_abort"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/archive.upload.write": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["archive_upload_write"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.catalog": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_catalog"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.catalog.delete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_catalog_delete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.catalog.read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_catalog_read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.folder.forget": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_folder_forget"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.folders": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_folders"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.location.change": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_location_change"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.location.cleanup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_location_cleanup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/backups.location.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["backups_location_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.autosave": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_autosave"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.begin_editing": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_begin_editing"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.create": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_create"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.edit": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_edit"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.finish_editing": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_finish_editing"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.history": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_history"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.inspect_placements": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_inspect_placements"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.inspect_tags": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_inspect_tags"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_list"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.move": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_move"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.resolve_deletion": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_resolve_deletion"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.resolve_placement": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_resolve_placement"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.resolve_tag": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_resolve_tag"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.resolve_text": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_resolve_text"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_restore"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.restore_text": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_restore_text"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.search": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_search"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.set_completed": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_set_completed"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.set_tag": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_set_tag"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/card.trash": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["card_trash"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.create": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_create"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.inspect_positions": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_inspect_positions"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_list"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.move": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_move"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.rename": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_rename"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.resolve_deletion": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_resolve_deletion"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.resolve_name": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_resolve_name"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.resolve_position": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_resolve_position"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_restore"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/column.trash": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["column_trash"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/history.clear": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["history_clear"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/history.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["history_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/installation.cleanup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["installation_cleanup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/installation.setup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["installation_setup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/invitation.cancel": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["invitation_cancel"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/invitation.create": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["invitation_create"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/invitation.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["invitation_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/invitation.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["invitation_list"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/maintenance.execute": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["maintenance_execute"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/pairing.cancel": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pairing_cancel"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/pairing.confirm": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pairing_confirm"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/pairing.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pairing_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/pairing.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pairing_list"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/pairing.reject": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pairing_reject"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/pairing.unlink": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["pairing_unlink"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.backups.delete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_backups_delete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.backups.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_backups_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.backups.read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_backups_read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.backups.retry": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_backups_retry"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.create": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["create"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.export": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_export"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.import": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_import"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["list"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.recovery.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_recovery_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.recovery.inspect_missing": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_recovery_inspect_missing"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.recovery.pause": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_recovery_pause"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.recovery.read_backup": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_recovery_read_backup"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.recovery.restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_recovery_restore"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.recovery.restore_missing": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_recovery_restore_missing"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.rename": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["rename"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.resolve_deletion": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_resolve_deletion"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.resolve_name": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["space_resolve_name"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.restore": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["restore"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/space.trash": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["trash"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/sync.catalog": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["sync_catalog"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/sync.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["sync_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/sync.pause": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["sync_pause"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/sync.pull": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["sync_pull"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/sync.push": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["sync_push"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/sync.select": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["sync_select"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.create": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_create"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.delete": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_delete"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.list": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_list"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.read": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_read"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.rename": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_rename"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.resolve_deletion": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_resolve_deletion"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/tag.resolve_names": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["tag_resolve_names"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/trash.inspect": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["trash_inspect"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/trash.purge": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["trash_purge"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/trash.resolve_purge": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["trash_resolve_purge"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
    "/v1/commands/updates.execute": {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        get?: never;
        put?: never;
        post: operations["updates_execute"];
        delete?: never;
        options?: never;
        head?: never;
        patch?: never;
        trace?: never;
    };
}
export type webhooks = Record<string, never>;
export interface components {
    schemas: {
        AbortArchiveUpload: {
            upload: string;
        };
        AbortedArchiveUpload: {
            deleted: boolean;
            upload: string;
        };
        AccessList: {
            entries: components["schemas"]["AccessSnapshot"][];
            next?: string | null;
        };
        AccessMode: "read" | "read_write";
        AccessScope: components["schemas"]["AdministrationScope"] | components["schemas"]["AdministrationAndSpacesScope"] | components["schemas"]["SpacesScope"];
        AccessSnapshot: {
            expires_at_unix_ms?: number | null;
            revoked: boolean;
            scope: components["schemas"]["AccessScope"];
            subject: string;
            version: components["schemas"]["StateVersion"];
        };
        AdministrationAndSpacesKind: "administration_and_spaces";
        AdministrationAndSpacesScope: {
            kind: components["schemas"]["AdministrationAndSpacesKind"];
            spaces: {
                [key: string]: components["schemas"]["AccessMode"];
            };
        };
        AdministrationKind: "administration";
        AdministrationScope: {
            kind: components["schemas"]["AdministrationKind"];
        };
        ArchiveUploadStatus: {
            bytes: number;
            finalized: boolean;
            sha256?: string | null;
            upload: string;
        };
        AutosaveCard: {
            card: string;
            description: string;
            expected: components["schemas"]["StateVersion"];
            session: string;
            space: string;
            title: string;
        };
        BackupCatalog: {
            copies: components["schemas"]["CatalogCopy"][];
            unreadable: number;
        };
        BackupDeleted: {
            cleanup_pending: boolean;
            deleted: boolean;
        };
        BackupFolder: {
            id: string;
            label: string;
            writable: boolean;
        };
        BackupFolders: {
            folders: components["schemas"]["BackupFolder"][];
        };
        BackupLocation: {
            cleanup_pending: boolean;
            folder: string;
            is_default: boolean;
            version: components["schemas"]["StateVersion"];
        };
        BeginCardEditing: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        CancelInvitation: {
            expected: components["schemas"]["StateVersion"];
            invitation: string;
        };
        CancelPairing: {
            expected: components["schemas"]["StateVersion"];
            request: string;
        };
        CardHistory: {
            card: string;
            next?: string | null;
            space: string;
            version: components["schemas"]["StateVersion"];
            versions: components["schemas"]["CardTextVersion"][];
        };
        CardList: {
            cards: components["schemas"]["CardSnapshot"][];
        };
        CardPlacement: {
            column: string;
            rank: components["schemas"]["Rank"];
        };
        CardPlacements: {
            card: components["schemas"]["CardSnapshot"];
            choices: components["schemas"]["PlacementChoice"][];
        };
        CardSnapshot: {
            card: string;
            columns: string[];
            completed: boolean[];
            deletion_conflict?: boolean;
            deletion_groups: string[];
            descriptions: string[];
            placements?: components["schemas"]["CardPlacement"][];
            positions: components["schemas"]["Rank"][];
            space: string;
            state: components["schemas"]["SpaceState"];
            tags: string[];
            titles: string[];
            version: components["schemas"]["StateVersion"];
        };
        CardTags: {
            assignments: components["schemas"]["TagAssignment"][];
            card: components["schemas"]["CardSnapshot"];
        };
        CardTextVersion: {
            description: string;
            id: string;
            sequence: number;
            subject: string;
            title: string;
        };
        CatalogCopy: {
            created_at_unix_ms: number;
            digest: components["schemas"]["StateVersion"];
            id: string;
            kind: string;
            names: string[];
            space: string;
        };
        CatalogDelete: {
            copy: string;
            expected: components["schemas"]["StateVersion"];
            folder: string;
        };
        CatalogFolder: {
            folder: string;
        };
        CatalogRead: {
            copy: string;
            expected: components["schemas"]["StateVersion"];
            folder: string;
        };
        CatalogSync: Record<string, never>;
        ChangeBackupLocation: {
            expected: components["schemas"]["StateVersion"];
            folder: string;
        };
        CleanupBackupLocation: {
            expected: components["schemas"]["StateVersion"];
        };
        CleanupCommand: {
            action: "inspect";
        } | {
            action: "prepare";
            expected: components["schemas"]["StateVersion"];
            selection: components["schemas"]["CleanupSelection"];
        } | {
            action: "apply";
            confirm_final_loss: boolean;
            expected: components["schemas"]["StateVersion"];
            plan: string;
        } | {
            action: "continue";
            confirm_final_loss: boolean;
            expected: components["schemas"]["StateVersion"];
            plan: string;
        } | {
            action: "cancel";
            expected: components["schemas"]["StateVersion"];
            plan: string;
        };
        CleanupItem: {
            bytes: number;
            files: string[];
            kind: string;
            location: string;
        };
        CleanupPhase: "preparing" | "prepared" | "applying" | "completed" | "cancelled";
        CleanupPlan: {
            id: string;
            items: components["schemas"]["CleanupItem"][];
            phase: components["schemas"]["CleanupPhase"];
            preserved_unknown_files: number;
            removed_files: number;
            selection: components["schemas"]["CleanupSelection"];
            total_bytes: number;
        };
        CleanupSelection: {
            automatic_copies: boolean;
            working_data: boolean;
        };
        CleanupView: {
            normal_ready: boolean;
            plan?: components["schemas"]["CleanupPlan"] | null;
            reset_epoch?: string | null;
            version: components["schemas"]["StateVersion"];
        };
        ClearHistory: {
            card?: string | null;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        ColumnList: {
            columns: components["schemas"]["ColumnSnapshot"][];
        };
        ColumnPositionChoice: {
            before?: string | null;
            position: components["schemas"]["Rank"];
        };
        ColumnPositions: {
            choices: components["schemas"]["ColumnPositionChoice"][];
            column: components["schemas"]["ColumnSnapshot"];
        };
        ColumnSnapshot: {
            column: string;
            contents?: components["schemas"]["CardSnapshot"][] | null;
            deletion_groups: string[];
            empty: boolean;
            names: string[];
            positions: components["schemas"]["Rank"][];
            space: string;
            state: components["schemas"]["SpaceState"];
            version: components["schemas"]["StateVersion"];
        };
        CommandError: {
            code: components["schemas"]["ErrorCode"];
        };
        CommandFailure: {
            error: components["schemas"]["CommandError"];
            status: components["schemas"]["ErrorStatus"];
        };
        CommandRequest_AbortArchiveUpload: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                upload: string;
            };
        };
        CommandRequest_AutosaveCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                description: string;
                expected: components["schemas"]["StateVersion"];
                session: string;
                space: string;
                title: string;
            };
        };
        CommandRequest_BeginCardEditing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_CancelInvitation: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                invitation: string;
            };
        };
        CommandRequest_CancelPairing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                request: string;
            };
        };
        CommandRequest_CatalogDelete: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                copy: string;
                expected: components["schemas"]["StateVersion"];
                folder: string;
            };
        };
        CommandRequest_CatalogFolder: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                folder: string;
            };
        };
        CommandRequest_CatalogRead: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                copy: string;
                expected: components["schemas"]["StateVersion"];
                folder: string;
            };
        };
        CommandRequest_CatalogSync: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: Record<string, never>;
        };
        CommandRequest_ChangeBackupLocation: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                folder: string;
            };
        };
        CommandRequest_CleanupBackupLocation: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
            };
        };
        CommandRequest_CleanupCommand: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                action: "inspect";
            } | {
                action: "prepare";
                expected: components["schemas"]["StateVersion"];
                selection: components["schemas"]["CleanupSelection"];
            } | {
                action: "apply";
                confirm_final_loss: boolean;
                expected: components["schemas"]["StateVersion"];
                plan: string;
            } | {
                action: "continue";
                confirm_final_loss: boolean;
                expected: components["schemas"]["StateVersion"];
                plan: string;
            } | {
                action: "cancel";
                expected: components["schemas"]["StateVersion"];
                plan: string;
            };
        };
        CommandRequest_ClearHistory: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card?: string | null;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_ConfirmPairing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                expires_at_unix_ms?: number | null;
                request: string;
                scope: components["schemas"]["AccessScope"];
            };
        };
        CommandRequest_CreateCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                column: string;
                description: string;
                space: string;
                title: string;
            };
        };
        CommandRequest_CreateColumn: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                name: string;
                space: string;
            };
        };
        CommandRequest_CreateInvitation: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                invitation: string;
                verifier: components["schemas"]["InvitationVerifier"];
            };
        };
        CommandRequest_CreateSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                name: string;
                space: string;
            };
        };
        CommandRequest_CreateTag: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                name: string;
                space: string;
                tag: string;
            };
        };
        CommandRequest_DeleteDailyBackup: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                copy: string;
                space: string;
            };
        };
        CommandRequest_DeleteTag: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                space: string;
                tag: string;
            };
        };
        CommandRequest_EditCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                description: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
                title: string;
            };
        };
        CommandRequest_ExportSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                space: string;
            };
        };
        CommandRequest_FinishCardEditing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                session: string;
                space: string;
            };
        };
        CommandRequest_ForgetBackupFolder: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                folder: string;
            };
        };
        CommandRequest_ImportSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                archive?: string;
                upload?: components["schemas"]["StagedArchive"] | null;
            };
        };
        CommandRequest_InspectAccess: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                subject: string;
            };
        };
        CommandRequest_InspectBackupFolders: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: Record<string, never>;
        };
        CommandRequest_InspectBackupLocation: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: Record<string, never>;
        };
        CommandRequest_InspectCardPlacements: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                space: string;
            };
        };
        CommandRequest_InspectCardTags: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                space: string;
            };
        };
        CommandRequest_InspectColumnPositions: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                space: string;
            };
        };
        CommandRequest_InspectDailyBackups: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                space: string;
            };
        };
        CommandRequest_InspectHistory: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card?: string | null;
                space: string;
            };
        };
        CommandRequest_InspectInvitation: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                invitation: string;
            };
        };
        CommandRequest_InspectMissingRecovery: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                archive: string;
            };
        };
        CommandRequest_InspectPairing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                request: string;
            };
        };
        CommandRequest_InspectRecovery: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                space: string;
            };
        };
        CommandRequest_InspectSync: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                pairing: string;
                space: string;
            };
        };
        CommandRequest_InspectTrash: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                selection: components["schemas"]["TrashSelection"];
                space: string;
            };
        };
        CommandRequest_IssueAccess: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expires_at_unix_ms?: number | null;
                scope: components["schemas"]["AccessScope"];
                subject: string;
                verifier: components["schemas"]["KeyVerifier"];
            };
        };
        CommandRequest_ListAccess: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                after?: string | null;
            };
        };
        CommandRequest_ListCards: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                include_trashed: boolean;
                space: string;
            };
        };
        CommandRequest_ListColumns: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                include_trashed: boolean;
                space: string;
            };
        };
        CommandRequest_ListInvitations: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                after?: string | null;
            };
        };
        CommandRequest_ListPairings: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                after?: string | null;
            };
        };
        CommandRequest_ListSpaces: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                include_contents?: boolean | null;
                include_trashed: boolean;
            };
        };
        CommandRequest_ListTags: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                include_deleted: boolean;
                space: string;
            };
        };
        CommandRequest_MaintenanceCommand: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                action: "inspect";
            } | {
                action: "enter";
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "select_folder";
                expected: components["schemas"]["StateVersion"];
                root: string;
            } | {
                action: "prepare";
                copy: string;
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "apply";
                expected: components["schemas"]["StateVersion"];
                plan: string;
            } | {
                action: "continue";
                expected: components["schemas"]["StateVersion"];
                plan: string;
            } | {
                action: "cancel";
                expected: components["schemas"]["StateVersion"];
                plan: string;
            } | {
                action: "rollback";
                expected: components["schemas"]["StateVersion"];
                plan: string;
            } | {
                action: "retry";
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "delete_problem";
                expected: components["schemas"]["StateVersion"];
                problem: string;
            } | {
                action: "issue_access";
                expected: components["schemas"]["StateVersion"];
                expires_ms?: number | null;
                label: string;
                verifier: number[];
                writable: boolean;
            } | {
                action: "revoke_access";
                expected: components["schemas"]["StateVersion"];
                subject: string;
            };
        };
        CommandRequest_MoveCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                before?: string | null;
                card: string;
                column: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_MoveColumn: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                before?: string | null;
                column: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_PauseSync: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                pairing: string;
                paused: boolean;
                space: string;
            };
        };
        CommandRequest_PullSync: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                known: number[][];
                protocol: number;
                space: string;
            };
        };
        CommandRequest_PurgeTrash: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                selection: components["schemas"]["TrashSelection"];
                space: string;
            };
        };
        CommandRequest_PushSync: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                base: number[][];
                changes: string[];
                protocol: number;
                space: string;
            };
        };
        CommandRequest_ReadCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                space: string;
            };
        };
        CommandRequest_ReadCardHistory: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                after?: string | null;
                card: string;
                expected?: components["schemas"]["StateVersion"] | null;
                limit: number;
                space: string;
            };
        };
        CommandRequest_ReadColumn: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                space: string;
            };
        };
        CommandRequest_ReadDailyBackup: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                copy: string;
                space: string;
            };
        };
        CommandRequest_ReadSafetyBackup: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                safety: string;
                space: string;
            };
        };
        CommandRequest_ReadSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                include_column_contents?: boolean | null;
                space: string;
            };
        };
        CommandRequest_ReadTag: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                space: string;
                tag: string;
            };
        };
        CommandRequest_RecoveryPause: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                paused: boolean;
                space: string;
            };
        };
        CommandRequest_RejectPairing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                request: string;
            };
        };
        CommandRequest_RenameColumn: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                expected: components["schemas"]["StateVersion"];
                name: string;
                space: string;
            };
        };
        CommandRequest_RenameSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                name: string;
                space: string;
            };
        };
        CommandRequest_RenameTag: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                name: string;
                space: string;
                tag: string;
            };
        };
        CommandRequest_ReplaceAccess: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                expires_at_unix_ms?: number | null;
                scope: components["schemas"]["AccessScope"];
                subject: string;
                verifier: components["schemas"]["KeyVerifier"];
            };
        };
        CommandRequest_RequestPairing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                access_verifier: components["schemas"]["KeyVerifier"];
                invitation: string;
                label: string;
                request: string;
            };
        };
        CommandRequest_ResolveCardDeletion: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                keep: boolean;
                space: string;
            };
        };
        CommandRequest_ResolveCardPlacement: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                placement: components["schemas"]["CardPlacement"];
                space: string;
            };
        };
        CommandRequest_ResolveCardTag: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                expected_tag: components["schemas"]["StateVersion"];
                present: boolean;
                space: string;
                tag: string;
            };
        };
        CommandRequest_ResolveCardText: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                description: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
                title: string;
            };
        };
        CommandRequest_ResolveColumnDeletion: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                expected: components["schemas"]["StateVersion"];
                keep: boolean;
                space: string;
            };
        };
        CommandRequest_ResolveColumnName: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                expected: components["schemas"]["StateVersion"];
                name: string;
                space: string;
            };
        };
        CommandRequest_ResolveColumnPosition: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                expected: components["schemas"]["StateVersion"];
                position: components["schemas"]["Rank"];
                space: string;
            };
        };
        CommandRequest_ResolvePurge: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                keep: boolean;
                selection: components["schemas"]["TrashSelection"];
                space: string;
            };
        };
        CommandRequest_ResolveSpaceDeletion: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                keep: boolean;
                space: string;
            };
        };
        CommandRequest_ResolveSpaceName: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                name: string;
                space: string;
            };
        };
        CommandRequest_ResolveTagDeletion: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                keep: boolean;
                space: string;
                tag: string;
            };
        };
        CommandRequest_ResolveTagNames: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                names: components["schemas"]["TagNameChoice"][];
                space: string;
                tag: string;
            };
        };
        CommandRequest_RestoreCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                column?: string | null;
                expected: components["schemas"]["StateVersion"];
                expected_column?: components["schemas"]["StateVersion"] | null;
                space: string;
            };
        };
        CommandRequest_RestoreCardText: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
                text_version: string;
            };
        };
        CommandRequest_RestoreColumn: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_RestoreMissingSnapshot: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                archive: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_RestoreSnapshot: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                archive: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_RestoreSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_RetryDailyBackup: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                failed_sequence: number;
                space: string;
            };
        };
        CommandRequest_RevokeAccess: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                subject: string;
            };
        };
        CommandRequest_SearchCards: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                query: string;
                scope: components["schemas"]["SearchScope"];
            };
        };
        CommandRequest_SelectSync: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                pairing: string;
                selected: boolean;
                space: string;
            };
        };
        CommandRequest_SetCardCompleted: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                completed: boolean;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_SetCardTag: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                expected_tag: components["schemas"]["StateVersion"];
                present: boolean;
                space: string;
                tag: string;
            };
        };
        CommandRequest_SetupCommand: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                action: "inspect";
            } | {
                action: "initialize";
                confirmed: boolean;
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "cancel";
                expected: components["schemas"]["StateVersion"];
                initialization: [
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number,
                    number
                ];
            };
        };
        CommandRequest_TrashCard: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                card: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_TrashColumn: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                column: string;
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_TrashSpace: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                space: string;
            };
        };
        CommandRequest_UnlinkPairing: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                expected: components["schemas"]["StateVersion"];
                request: string;
            };
        };
        CommandRequest_UpdateCommand: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                action: "inspect";
            } | {
                action: "configure";
                automatic: boolean;
                channel: components["schemas"]["UpdateChannel"];
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "check";
            } | {
                action: "download";
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "cancel_download";
                expected: components["schemas"]["StateVersion"];
            } | {
                action: "install";
                expected: components["schemas"]["StateVersion"];
            };
        };
        CommandRequest_Value: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: unknown;
        };
        CommandRequest_WriteArchiveUpload: {
            id: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
            operation: string;
            parameters: {
                chunk: string;
                final: boolean;
                offset: number;
                upload: string;
            };
        };
        CommandResponse_AbortedArchiveUpload: components["schemas"]["CommandSuccess_AbortedArchiveUpload"] | components["schemas"]["CommandFailure"];
        CommandResponse_AccessList: components["schemas"]["CommandSuccess_AccessList"] | components["schemas"]["CommandFailure"];
        CommandResponse_AccessSnapshot: components["schemas"]["CommandSuccess_AccessSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_ArchiveUploadStatus: components["schemas"]["CommandSuccess_ArchiveUploadStatus"] | components["schemas"]["CommandFailure"];
        CommandResponse_BackupCatalog: components["schemas"]["CommandSuccess_BackupCatalog"] | components["schemas"]["CommandFailure"];
        CommandResponse_BackupDeleted: components["schemas"]["CommandSuccess_BackupDeleted"] | components["schemas"]["CommandFailure"];
        CommandResponse_BackupFolders: components["schemas"]["CommandSuccess_BackupFolders"] | components["schemas"]["CommandFailure"];
        CommandResponse_BackupLocation: components["schemas"]["CommandSuccess_BackupLocation"] | components["schemas"]["CommandFailure"];
        CommandResponse_CardHistory: components["schemas"]["CommandSuccess_CardHistory"] | components["schemas"]["CommandFailure"];
        CommandResponse_CardList: components["schemas"]["CommandSuccess_CardList"] | components["schemas"]["CommandFailure"];
        CommandResponse_CardPlacements: components["schemas"]["CommandSuccess_CardPlacements"] | components["schemas"]["CommandFailure"];
        CommandResponse_CardSnapshot: components["schemas"]["CommandSuccess_CardSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_CardTags: components["schemas"]["CommandSuccess_CardTags"] | components["schemas"]["CommandFailure"];
        CommandResponse_CleanupView: components["schemas"]["CommandSuccess_CleanupView"] | components["schemas"]["CommandFailure"];
        CommandResponse_ColumnList: components["schemas"]["CommandSuccess_ColumnList"] | components["schemas"]["CommandFailure"];
        CommandResponse_ColumnPositions: components["schemas"]["CommandSuccess_ColumnPositions"] | components["schemas"]["CommandFailure"];
        CommandResponse_ColumnSnapshot: components["schemas"]["CommandSuccess_ColumnSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_DailyBackups: components["schemas"]["CommandSuccess_DailyBackups"] | components["schemas"]["CommandFailure"];
        CommandResponse_HistoryPreview: components["schemas"]["CommandSuccess_HistoryPreview"] | components["schemas"]["CommandFailure"];
        CommandResponse_ImportedSpace: components["schemas"]["CommandSuccess_ImportedSpace"] | components["schemas"]["CommandFailure"];
        CommandResponse_InvitationList: components["schemas"]["CommandSuccess_InvitationList"] | components["schemas"]["CommandFailure"];
        CommandResponse_InvitationSnapshot: components["schemas"]["CommandSuccess_InvitationSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_MaintenanceView: components["schemas"]["CommandSuccess_MaintenanceView"] | components["schemas"]["CommandFailure"];
        CommandResponse_MissingRecoveryState: components["schemas"]["CommandSuccess_MissingRecoveryState"] | components["schemas"]["CommandFailure"];
        CommandResponse_PairingList: components["schemas"]["CommandSuccess_PairingList"] | components["schemas"]["CommandFailure"];
        CommandResponse_PairingSnapshot: components["schemas"]["CommandSuccess_PairingSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_RecoveryState: components["schemas"]["CommandSuccess_RecoveryState"] | components["schemas"]["CommandFailure"];
        CommandResponse_RestoredSnapshot: components["schemas"]["CommandSuccess_RestoredSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_SearchResults: components["schemas"]["CommandSuccess_SearchResults"] | components["schemas"]["CommandFailure"];
        CommandResponse_SetupView: components["schemas"]["CommandSuccess_SetupView"] | components["schemas"]["CommandFailure"];
        CommandResponse_SpaceArchive: components["schemas"]["CommandSuccess_SpaceArchive"] | components["schemas"]["CommandFailure"];
        CommandResponse_SpaceList: components["schemas"]["CommandSuccess_SpaceList"] | components["schemas"]["CommandFailure"];
        CommandResponse_SpaceSnapshot: components["schemas"]["CommandSuccess_SpaceSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_SyncCatalog: components["schemas"]["CommandSuccess_SyncCatalog"] | components["schemas"]["CommandFailure"];
        CommandResponse_SyncControl: components["schemas"]["CommandSuccess_SyncControl"] | components["schemas"]["CommandFailure"];
        CommandResponse_SyncPage: components["schemas"]["CommandSuccess_SyncPage"] | components["schemas"]["CommandFailure"];
        CommandResponse_TagList: components["schemas"]["CommandSuccess_TagList"] | components["schemas"]["CommandFailure"];
        CommandResponse_TagSnapshot: components["schemas"]["CommandSuccess_TagSnapshot"] | components["schemas"]["CommandFailure"];
        CommandResponse_TrashPreview: components["schemas"]["CommandSuccess_TrashPreview"] | components["schemas"]["CommandFailure"];
        CommandResponse_UpdateView: components["schemas"]["CommandSuccess_UpdateView"] | components["schemas"]["CommandFailure"];
        CommandResponse_Value: components["schemas"]["CommandSuccess_Value"] | components["schemas"]["CommandFailure"];
        CommandSuccess_AbortedArchiveUpload: {
            replayed: boolean;
            result: {
                deleted: boolean;
                upload: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_AccessList: {
            replayed: boolean;
            result: {
                entries: components["schemas"]["AccessSnapshot"][];
                next?: string | null;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_AccessSnapshot: {
            replayed: boolean;
            result: {
                expires_at_unix_ms?: number | null;
                revoked: boolean;
                scope: components["schemas"]["AccessScope"];
                subject: string;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_ArchiveUploadStatus: {
            replayed: boolean;
            result: {
                bytes: number;
                finalized: boolean;
                sha256?: string | null;
                upload: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_BackupCatalog: {
            replayed: boolean;
            result: {
                copies: components["schemas"]["CatalogCopy"][];
                unreadable: number;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_BackupDeleted: {
            replayed: boolean;
            result: {
                cleanup_pending: boolean;
                deleted: boolean;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_BackupFolders: {
            replayed: boolean;
            result: {
                folders: components["schemas"]["BackupFolder"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_BackupLocation: {
            replayed: boolean;
            result: {
                cleanup_pending: boolean;
                folder: string;
                is_default: boolean;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_CardHistory: {
            replayed: boolean;
            result: {
                card: string;
                next?: string | null;
                space: string;
                version: components["schemas"]["StateVersion"];
                versions: components["schemas"]["CardTextVersion"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_CardList: {
            replayed: boolean;
            result: {
                cards: components["schemas"]["CardSnapshot"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_CardPlacements: {
            replayed: boolean;
            result: {
                card: components["schemas"]["CardSnapshot"];
                choices: components["schemas"]["PlacementChoice"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_CardSnapshot: {
            replayed: boolean;
            result: {
                card: string;
                columns: string[];
                completed: boolean[];
                deletion_conflict?: boolean;
                deletion_groups: string[];
                descriptions: string[];
                placements?: components["schemas"]["CardPlacement"][];
                positions: components["schemas"]["Rank"][];
                space: string;
                state: components["schemas"]["SpaceState"];
                tags: string[];
                titles: string[];
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_CardTags: {
            replayed: boolean;
            result: {
                assignments: components["schemas"]["TagAssignment"][];
                card: components["schemas"]["CardSnapshot"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_CleanupView: {
            replayed: boolean;
            result: {
                normal_ready: boolean;
                plan?: components["schemas"]["CleanupPlan"] | null;
                reset_epoch?: string | null;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_ColumnList: {
            replayed: boolean;
            result: {
                columns: components["schemas"]["ColumnSnapshot"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_ColumnPositions: {
            replayed: boolean;
            result: {
                choices: components["schemas"]["ColumnPositionChoice"][];
                column: components["schemas"]["ColumnSnapshot"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_ColumnSnapshot: {
            replayed: boolean;
            result: {
                column: string;
                contents?: components["schemas"]["CardSnapshot"][] | null;
                deletion_groups: string[];
                empty: boolean;
                names: string[];
                positions: components["schemas"]["Rank"][];
                space: string;
                state: components["schemas"]["SpaceState"];
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_DailyBackups: {
            replayed: boolean;
            result: {
                cleanup_pending: boolean;
                copies: components["schemas"]["DailyCopy"][];
                failed_sequence?: number | null;
                last_success?: components["schemas"]["DailyCopy"] | null;
                retry_after_ms?: number | null;
                space: string;
                status: components["schemas"]["DailyStatus"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_HistoryPreview: {
            replayed: boolean;
            result: {
                card?: string | null;
                entries: components["schemas"]["HistoryEntry"][];
                removable_bytes: number;
                space: string;
                text_bytes: number;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_ImportedSpace: {
            replayed: boolean;
            result: {
                space: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_InvitationList: {
            replayed: boolean;
            result: {
                entries: components["schemas"]["InvitationSnapshot"][];
                next?: string | null;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_InvitationSnapshot: {
            replayed: boolean;
            result: {
                created_at_unix_ms: number;
                expires_at_unix_ms: number;
                invitation: string;
                status: components["schemas"]["InvitationStatus"];
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_MaintenanceView: {
            replayed: boolean;
            result: {
                access: components["schemas"]["MaintenanceAccess"][];
                copies: components["schemas"]["FullCopy"][];
                endpoint?: string | null;
                folder?: string | null;
                folder_available: boolean;
                issued_subject?: string | null;
                normal_ready: boolean;
                owner: boolean;
                plan?: components["schemas"]["RecoveryPlan"] | null;
                problems: string[];
                reason?: string | null;
                version: components["schemas"]["StateVersion"];
                writable: boolean;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_MissingRecoveryState: {
            replayed: boolean;
            result: {
                names: string[];
                space: string;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_PairingList: {
            replayed: boolean;
            result: {
                entries: components["schemas"]["PairingSnapshot"][];
                next?: string | null;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_PairingSnapshot: {
            replayed: boolean;
            result: {
                created_at_unix_ms: number;
                invitation: string;
                label: string;
                request: string;
                status: components["schemas"]["PairingStatus"];
                subject?: string | null;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_RecoveryState: {
            replayed: boolean;
            result: {
                backup?: components["schemas"]["SafetyBackup"] | null;
                cleanup_pending: boolean;
                pause_version: components["schemas"]["StateVersion"];
                paused: boolean;
                space: string;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_RestoredSnapshot: {
            replayed: boolean;
            result: {
                safety: string;
                space: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SearchResults: {
            replayed: boolean;
            result: {
                spaces: components["schemas"]["SearchSpace"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SetupView: {
            replayed: boolean;
            result: {
                initialization?: components["schemas"]["SetupId"] | null;
                pending_expected?: components["schemas"]["StateVersion"] | null;
                phase: components["schemas"]["SetupPhase"];
                subject?: string | null;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SpaceArchive: {
            replayed: boolean;
            result: {
                archive: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SpaceList: {
            replayed: boolean;
            result: {
                spaces: components["schemas"]["SpaceSnapshot"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SpaceSnapshot: {
            replayed: boolean;
            result: {
                contents?: components["schemas"]["SpaceContents"] | null;
                deletion_groups: string[];
                empty: boolean;
                names: string[];
                space: string;
                state: components["schemas"]["SpaceState"];
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SyncCatalog: {
            replayed: boolean;
            result: {
                format: number;
                pairing: string;
                protocol: number;
                spaces: components["schemas"]["SyncEntry"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SyncControl: {
            replayed: boolean;
            result: {
                pairing: string;
                pause_version: components["schemas"]["StateVersion"];
                paused: boolean;
                selected: boolean;
                selection_version: components["schemas"]["StateVersion"];
                space: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_SyncPage: {
            replayed: boolean;
            result: {
                base: number[][];
                changes: string[];
                complete: boolean;
                heads: number[][];
                protocol: number;
                space: string;
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_TagList: {
            replayed: boolean;
            result: {
                tags: components["schemas"]["TagSnapshot"][];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_TagSnapshot: {
            replayed: boolean;
            result: {
                deletion_conflict?: boolean;
                name_group?: string[];
                names: string[];
                space: string;
                state: components["schemas"]["TagState"];
                tag: string;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_TrashPreview: {
            replayed: boolean;
            result: {
                cards: components["schemas"]["CardSnapshot"][];
                columns: components["schemas"]["ColumnSnapshot"][];
                conflicts: string[];
                includes_space: boolean;
                selection: components["schemas"]["TrashSelection"];
                space: string;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_UpdateView: {
            replayed: boolean;
            result: {
                automatic: boolean;
                can_download: boolean;
                channel: components["schemas"]["UpdateChannel"];
                download: components["schemas"]["UpdateDownload"];
                failure?: components["schemas"]["UpdateFailure"] | null;
                installation_channel: string;
                installed_version: string;
                last_attempt_ms?: number | null;
                last_success_ms?: number | null;
                manual_after_ms: number;
                next_automatic_ms?: number | null;
                release?: components["schemas"]["UpdateRelease"] | null;
                status: components["schemas"]["UpdateStatus"];
                target?: components["schemas"]["UpdateTarget"] | null;
                version: components["schemas"]["StateVersion"];
            };
            status: components["schemas"]["SuccessStatus"];
        };
        CommandSuccess_Value: {
            replayed: boolean;
            result: unknown;
            status: components["schemas"]["SuccessStatus"];
        };
        ConfirmPairing: {
            expected: components["schemas"]["StateVersion"];
            expires_at_unix_ms?: number | null;
            request: string;
            scope: components["schemas"]["AccessScope"];
        };
        CreateCard: {
            card: string;
            column: string;
            description: string;
            space: string;
            title: string;
        };
        CreateColumn: {
            column: string;
            name: string;
            space: string;
        };
        CreateInvitation: {
            invitation: string;
            verifier: components["schemas"]["InvitationVerifier"];
        };
        CreateSpace: {
            name: string;
            space: string;
        };
        CreateTag: {
            name: string;
            space: string;
            tag: string;
        };
        DailyBackups: {
            cleanup_pending: boolean;
            copies: components["schemas"]["DailyCopy"][];
            failed_sequence?: number | null;
            last_success?: components["schemas"]["DailyCopy"] | null;
            retry_after_ms?: number | null;
            space: string;
            status: components["schemas"]["DailyStatus"];
        };
        DailyCopy: {
            created_at_unix_ms: number;
            id: string;
        };
        DailyStatus: "ready" | "saved" | "unchanged" | "daily_limit" | "waiting" | "unavailable" | "calendar_rollback" | "running";
        DeleteDailyBackup: {
            copy: string;
            space: string;
        };
        DeleteTag: {
            expected: components["schemas"]["StateVersion"];
            space: string;
            tag: string;
        };
        EditCard: {
            card: string;
            description: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
            title: string;
        };
        ErrorCode: "invalid_request" | "incompatible_sync" | "access_denied" | "not_found" | "stale_state" | "conflict" | "command_mismatch" | "unavailable" | "outcome_unknown";
        ErrorStatus: "error";
        ExportSpace: {
            space: string;
        };
        FinishCardEditing: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            session: string;
            space: string;
        };
        ForgetBackupFolder: {
            folder: string;
        };
        FullCopy: {
            created_at_unix_ms: number;
            id: string;
            spaces: number;
        };
        HistoryEntry: {
            card: string;
            retained: boolean;
            version: components["schemas"]["CardTextVersion"];
        };
        HistoryPreview: {
            card?: string | null;
            entries: components["schemas"]["HistoryEntry"][];
            removable_bytes: number;
            space: string;
            text_bytes: number;
            version: components["schemas"]["StateVersion"];
        };
        ImportSpace: {
            archive?: string;
            upload?: components["schemas"]["StagedArchive"] | null;
        };
        ImportedSpace: {
            space: string;
        };
        InspectAccess: {
            subject: string;
        };
        InspectBackupFolders: Record<string, never>;
        InspectBackupLocation: Record<string, never>;
        InspectCardPlacements: {
            card: string;
            space: string;
        };
        InspectCardTags: {
            card: string;
            space: string;
        };
        InspectColumnPositions: {
            column: string;
            space: string;
        };
        InspectDailyBackups: {
            space: string;
        };
        InspectHistory: {
            card?: string | null;
            space: string;
        };
        InspectInvitation: {
            invitation: string;
        };
        InspectMissingRecovery: {
            archive: string;
        };
        InspectPairing: {
            request: string;
        };
        InspectRecovery: {
            space: string;
        };
        InspectSync: {
            pairing: string;
            space: string;
        };
        InspectTrash: {
            selection: components["schemas"]["TrashSelection"];
            space: string;
        };
        InvitationList: {
            entries: components["schemas"]["InvitationSnapshot"][];
            next?: string | null;
        };
        InvitationSnapshot: {
            created_at_unix_ms: number;
            expires_at_unix_ms: number;
            invitation: string;
            status: components["schemas"]["InvitationStatus"];
            version: components["schemas"]["StateVersion"];
        };
        InvitationStatus: "open" | "expired" | "cancelled" | "used" | "locked";
        InvitationVerifier: number[];
        IssueAccess: {
            expires_at_unix_ms?: number | null;
            scope: components["schemas"]["AccessScope"];
            subject: string;
            verifier: components["schemas"]["KeyVerifier"];
        };
        KeyVerifier: number[];
        ListAccess: {
            after?: string | null;
        };
        ListCards: {
            include_trashed: boolean;
            space: string;
        };
        ListColumns: {
            include_trashed: boolean;
            space: string;
        };
        ListInvitations: {
            after?: string | null;
        };
        ListPairings: {
            after?: string | null;
        };
        ListSpaces: {
            include_contents?: boolean | null;
            include_trashed: boolean;
        };
        ListTags: {
            include_deleted: boolean;
            space: string;
        };
        MaintenanceAccess: {
            expires_ms?: number | null;
            label: string;
            revoked: boolean;
            subject: string;
            writable: boolean;
        };
        MaintenanceCommand: {
            action: "inspect";
        } | {
            action: "enter";
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "select_folder";
            expected: components["schemas"]["StateVersion"];
            root: string;
        } | {
            action: "prepare";
            copy: string;
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "apply";
            expected: components["schemas"]["StateVersion"];
            plan: string;
        } | {
            action: "continue";
            expected: components["schemas"]["StateVersion"];
            plan: string;
        } | {
            action: "cancel";
            expected: components["schemas"]["StateVersion"];
            plan: string;
        } | {
            action: "rollback";
            expected: components["schemas"]["StateVersion"];
            plan: string;
        } | {
            action: "retry";
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "delete_problem";
            expected: components["schemas"]["StateVersion"];
            problem: string;
        } | {
            action: "issue_access";
            expected: components["schemas"]["StateVersion"];
            expires_ms?: number | null;
            label: string;
            verifier: number[];
            writable: boolean;
        } | {
            action: "revoke_access";
            expected: components["schemas"]["StateVersion"];
            subject: string;
        };
        MaintenanceView: {
            access: components["schemas"]["MaintenanceAccess"][];
            copies: components["schemas"]["FullCopy"][];
            endpoint?: string | null;
            folder?: string | null;
            folder_available: boolean;
            issued_subject?: string | null;
            normal_ready: boolean;
            owner: boolean;
            plan?: components["schemas"]["RecoveryPlan"] | null;
            problems: string[];
            reason?: string | null;
            version: components["schemas"]["StateVersion"];
            writable: boolean;
        };
        MissingRecoveryState: {
            names: string[];
            space: string;
            version: components["schemas"]["StateVersion"];
        };
        MoveCard: {
            before?: string | null;
            card: string;
            column: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        MoveColumn: {
            before?: string | null;
            column: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        PairingList: {
            entries: components["schemas"]["PairingSnapshot"][];
            next?: string | null;
        };
        PairingSnapshot: {
            created_at_unix_ms: number;
            invitation: string;
            label: string;
            request: string;
            status: components["schemas"]["PairingStatus"];
            subject?: string | null;
            version: components["schemas"]["StateVersion"];
        };
        PairingStatus: "pending" | "cancelled" | "rejected" | "confirmed" | "unlinked";
        PauseSync: {
            expected: components["schemas"]["StateVersion"];
            pairing: string;
            paused: boolean;
            space: string;
        };
        PlacementChoice: {
            before?: string | null;
            placement: components["schemas"]["CardPlacement"];
        };
        PullSync: {
            known: number[][];
            protocol: number;
            space: string;
        };
        PurgeTrash: {
            expected: components["schemas"]["StateVersion"];
            selection: components["schemas"]["TrashSelection"];
            space: string;
        };
        PushSync: {
            base: number[][];
            changes: string[];
            protocol: number;
            space: string;
        };
        Rank: number | components["schemas"]["RankPart"][];
        RankPart: {
            digit: number;
            id: string;
        };
        ReadCard: {
            card: string;
            space: string;
        };
        ReadCardHistory: {
            after?: string | null;
            card: string;
            expected?: components["schemas"]["StateVersion"] | null;
            limit: number;
            space: string;
        };
        ReadColumn: {
            column: string;
            space: string;
        };
        ReadDailyBackup: {
            copy: string;
            space: string;
        };
        ReadSafetyBackup: {
            safety: string;
            space: string;
        };
        ReadSpace: {
            include_column_contents?: boolean | null;
            space: string;
        };
        ReadTag: {
            space: string;
            tag: string;
        };
        RecoveryPause: {
            expected: components["schemas"]["StateVersion"];
            paused: boolean;
            space: string;
        };
        RecoveryPhase: "prepared" | "applying" | "restored" | "reverting" | "reverted" | "cancelled";
        RecoveryPlan: {
            copy: string;
            created_at_unix_ms: number;
            id: string;
            phase: components["schemas"]["RecoveryPhase"];
            problem: string;
            spaces: number;
        };
        RecoveryState: {
            backup?: components["schemas"]["SafetyBackup"] | null;
            cleanup_pending: boolean;
            pause_version: components["schemas"]["StateVersion"];
            paused: boolean;
            space: string;
            version: components["schemas"]["StateVersion"];
        };
        RejectPairing: {
            expected: components["schemas"]["StateVersion"];
            request: string;
        };
        RenameColumn: {
            column: string;
            expected: components["schemas"]["StateVersion"];
            name: string;
            space: string;
        };
        RenameSpace: {
            expected: components["schemas"]["StateVersion"];
            name: string;
            space: string;
        };
        RenameTag: {
            expected: components["schemas"]["StateVersion"];
            name: string;
            space: string;
            tag: string;
        };
        ReplaceAccess: {
            expected: components["schemas"]["StateVersion"];
            expires_at_unix_ms?: number | null;
            scope: components["schemas"]["AccessScope"];
            subject: string;
            verifier: components["schemas"]["KeyVerifier"];
        };
        RequestPairing: {
            access_verifier: components["schemas"]["KeyVerifier"];
            invitation: string;
            label: string;
            request: string;
        };
        ResolveCardDeletion: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            keep: boolean;
            space: string;
        };
        ResolveCardPlacement: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            placement: components["schemas"]["CardPlacement"];
            space: string;
        };
        ResolveCardTag: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            expected_tag: components["schemas"]["StateVersion"];
            present: boolean;
            space: string;
            tag: string;
        };
        ResolveCardText: {
            card: string;
            description: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
            title: string;
        };
        ResolveColumnDeletion: {
            column: string;
            expected: components["schemas"]["StateVersion"];
            keep: boolean;
            space: string;
        };
        ResolveColumnName: {
            column: string;
            expected: components["schemas"]["StateVersion"];
            name: string;
            space: string;
        };
        ResolveColumnPosition: {
            column: string;
            expected: components["schemas"]["StateVersion"];
            position: components["schemas"]["Rank"];
            space: string;
        };
        ResolvePurge: {
            expected: components["schemas"]["StateVersion"];
            keep: boolean;
            selection: components["schemas"]["TrashSelection"];
            space: string;
        };
        ResolveSpaceDeletion: {
            expected: components["schemas"]["StateVersion"];
            keep: boolean;
            space: string;
        };
        ResolveSpaceName: {
            expected: components["schemas"]["StateVersion"];
            name: string;
            space: string;
        };
        ResolveTagDeletion: {
            expected: components["schemas"]["StateVersion"];
            keep: boolean;
            space: string;
            tag: string;
        };
        ResolveTagNames: {
            names: components["schemas"]["TagNameChoice"][];
            space: string;
            tag: string;
        };
        RestoreCard: {
            card: string;
            column?: string | null;
            expected: components["schemas"]["StateVersion"];
            expected_column?: components["schemas"]["StateVersion"] | null;
            space: string;
        };
        RestoreCardText: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
            text_version: string;
        };
        RestoreColumn: {
            column: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        RestoreMissingSnapshot: {
            archive: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        RestoreSnapshot: {
            archive: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        RestoreSpace: {
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        RestoredSnapshot: {
            safety: string;
            space: string;
        };
        RetryDailyBackup: {
            failed_sequence: number;
            space: string;
        };
        RevokeAccess: {
            expected: components["schemas"]["StateVersion"];
            subject: string;
        };
        SafetyBackup: {
            created_at_unix_ms: number;
            id: string;
        };
        SearchAllKind: "all";
        SearchAllScope: {
            kind: components["schemas"]["SearchAllKind"];
        };
        SearchCards: {
            query: string;
            scope: components["schemas"]["SearchScope"];
        };
        SearchHit: {
            card: components["schemas"]["CardSnapshot"];
            placement_conflict: boolean;
        };
        SearchResults: {
            spaces: components["schemas"]["SearchSpace"][];
        };
        SearchScope: components["schemas"]["SearchSpaceScope"] | components["schemas"]["SearchAllScope"];
        SearchSpace: {
            hits: components["schemas"]["SearchHit"][];
            space: components["schemas"]["SpaceSnapshot"];
        };
        SearchSpaceKind: "space";
        SearchSpaceScope: {
            kind: components["schemas"]["SearchSpaceKind"];
            space: string;
        };
        SelectSync: {
            expected: components["schemas"]["StateVersion"];
            pairing: string;
            selected: boolean;
            space: string;
        };
        SetCardCompleted: {
            card: string;
            completed: boolean;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        SetCardTag: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            expected_tag: components["schemas"]["StateVersion"];
            present: boolean;
            space: string;
            tag: string;
        };
        SetupCommand: {
            action: "inspect";
        } | {
            action: "initialize";
            confirmed: boolean;
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "cancel";
            expected: components["schemas"]["StateVersion"];
            initialization: [
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number,
                number
            ];
        };
        SetupId: [
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number,
            number
        ];
        SetupPhase: "available" | "pending" | "initialized" | "blocked";
        SetupView: {
            initialization?: components["schemas"]["SetupId"] | null;
            pending_expected?: components["schemas"]["StateVersion"] | null;
            phase: components["schemas"]["SetupPhase"];
            subject?: string | null;
            version: components["schemas"]["StateVersion"];
        };
        SpaceArchive: {
            archive: string;
        };
        SpaceContents: {
            cards: components["schemas"]["CardSnapshot"][];
            columns: components["schemas"]["ColumnSnapshot"][];
            tags: components["schemas"]["TagSnapshot"][];
        };
        SpaceList: {
            spaces: components["schemas"]["SpaceSnapshot"][];
        };
        SpaceSnapshot: {
            contents?: components["schemas"]["SpaceContents"] | null;
            deletion_groups: string[];
            empty: boolean;
            names: string[];
            space: string;
            state: components["schemas"]["SpaceState"];
            version: components["schemas"]["StateVersion"];
        };
        SpaceState: "active" | "trashed" | "conflicted";
        SpacesKind: "spaces";
        SpacesScope: {
            kind: components["schemas"]["SpacesKind"];
            spaces: {
                [key: string]: components["schemas"]["AccessMode"];
            };
        };
        StagedArchive: {
            bytes: number;
            sha256: string;
            upload: string;
        };
        StateVersion: number[];
        SuccessStatus: "ok";
        SyncCatalog: {
            format: number;
            pairing: string;
            protocol: number;
            spaces: components["schemas"]["SyncEntry"][];
        };
        SyncControl: {
            pairing: string;
            pause_version: components["schemas"]["StateVersion"];
            paused: boolean;
            selected: boolean;
            selection_version: components["schemas"]["StateVersion"];
            space: string;
        };
        SyncEntry: {
            names: string[];
            paused: boolean;
            selected: boolean;
            space: string;
            writable: boolean;
        };
        SyncPage: {
            base: number[][];
            changes: string[];
            complete: boolean;
            heads: number[][];
            protocol: number;
            space: string;
        };
        TagAssignment: {
            tag: string;
            values: boolean[];
        };
        TagList: {
            tags: components["schemas"]["TagSnapshot"][];
        };
        TagNameChoice: {
            expected: components["schemas"]["StateVersion"];
            name: string;
            tag: string;
        };
        TagSnapshot: {
            deletion_conflict?: boolean;
            name_group?: string[];
            names: string[];
            space: string;
            state: components["schemas"]["TagState"];
            tag: string;
            version: components["schemas"]["StateVersion"];
        };
        TagState: "active" | "deleted" | "conflicted";
        TrashCard: {
            card: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        TrashColumn: {
            column: string;
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        TrashPreview: {
            cards: components["schemas"]["CardSnapshot"][];
            columns: components["schemas"]["ColumnSnapshot"][];
            conflicts: string[];
            includes_space: boolean;
            selection: components["schemas"]["TrashSelection"];
            space: string;
            version: components["schemas"]["StateVersion"];
        };
        TrashSelection: {
            kind: "all";
        } | {
            kind: "space";
        } | {
            cards: string[];
            columns: string[];
            kind: "objects";
        };
        TrashSpace: {
            expected: components["schemas"]["StateVersion"];
            space: string;
        };
        UnlinkPairing: {
            expected: components["schemas"]["StateVersion"];
            request: string;
        };
        UpdateChannel: "stable" | "nightly";
        UpdateCommand: {
            action: "inspect";
        } | {
            action: "configure";
            automatic: boolean;
            channel: components["schemas"]["UpdateChannel"];
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "check";
        } | {
            action: "download";
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "cancel_download";
            expected: components["schemas"]["StateVersion"];
        } | {
            action: "install";
            expected: components["schemas"]["StateVersion"];
        };
        UpdateDownload: {
            channel?: components["schemas"]["UpdateChannel"] | null;
            downloaded_bytes: number;
            failure?: components["schemas"]["UpdateFailure"] | null;
            sha256?: string | null;
            status: components["schemas"]["UpdateDownloadStatus"];
            target?: components["schemas"]["UpdateTarget"] | null;
            total_bytes?: number | null;
            version?: string | null;
        };
        UpdateDownloadStatus: "idle" | "downloading" | "verifying" | "ready" | "permission_required" | "installing" | "failed";
        UpdateFailure: "network" | "invalid_feed" | "rate_limited" | "interrupted" | "untrusted_signature" | "checksum_mismatch" | "channel_mismatch" | "target_mismatch" | "downgrade_rejected" | "certificate_mismatch" | "verification_unavailable" | "install_permission_denied" | "install_failed" | "cancelled";
        UpdateRelease: {
            channel: components["schemas"]["UpdateChannel"];
            manifest_url?: string | null;
            package_bytes?: number | null;
            package_name?: string | null;
            package_url?: string | null;
            signature_url?: string | null;
            url: string;
            version: string;
        };
        UpdateStatus: "never" | "checking" | "current" | "available" | "failed";
        UpdateTarget: "windows_x64" | "android_aarch64" | "android_x86_64";
        UpdateView: {
            automatic: boolean;
            can_download: boolean;
            channel: components["schemas"]["UpdateChannel"];
            download: components["schemas"]["UpdateDownload"];
            failure?: components["schemas"]["UpdateFailure"] | null;
            installation_channel: string;
            installed_version: string;
            last_attempt_ms?: number | null;
            last_success_ms?: number | null;
            manual_after_ms: number;
            next_automatic_ms?: number | null;
            release?: components["schemas"]["UpdateRelease"] | null;
            status: components["schemas"]["UpdateStatus"];
            target?: components["schemas"]["UpdateTarget"] | null;
            version: components["schemas"]["StateVersion"];
        };
        WriteArchiveUpload: {
            chunk: string;
            final: boolean;
            offset: number;
            upload: string;
        };
    };
    responses: never;
    parameters: never;
    requestBodies: never;
    headers: never;
    pathItems: never;
}
export type $defs = Record<string, never>;
export interface operations {
    inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectAccess"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_AccessSnapshot"];
                };
            };
        };
    };
    issue_access: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_IssueAccess"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_AccessSnapshot"];
                };
            };
        };
    };
    list_access: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListAccess"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_AccessList"];
                };
            };
        };
    };
    replace_access: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReplaceAccess"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_AccessSnapshot"];
                };
            };
        };
    };
    revoke: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RevokeAccess"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_AccessSnapshot"];
                };
            };
        };
    };
    archive_upload_abort: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_AbortArchiveUpload"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_AbortedArchiveUpload"];
                };
            };
        };
    };
    archive_upload_write: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_WriteArchiveUpload"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ArchiveUploadStatus"];
                };
            };
        };
    };
    backups_catalog: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CatalogFolder"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupCatalog"];
                };
            };
        };
    };
    backups_catalog_delete: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CatalogDelete"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupDeleted"];
                };
            };
        };
    };
    backups_catalog_read: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CatalogRead"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceArchive"];
                };
            };
        };
    };
    backups_folder_forget: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ForgetBackupFolder"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupFolders"];
                };
            };
        };
    };
    backups_folders: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectBackupFolders"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupFolders"];
                };
            };
        };
    };
    backups_location_change: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ChangeBackupLocation"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupLocation"];
                };
            };
        };
    };
    backups_location_cleanup: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CleanupBackupLocation"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupLocation"];
                };
            };
        };
    };
    backups_location_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectBackupLocation"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_BackupLocation"];
                };
            };
        };
    };
    card_autosave: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_AutosaveCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_begin_editing: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_BeginCardEditing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_create: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CreateCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_edit: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_EditCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_finish_editing: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_FinishCardEditing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_history: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadCardHistory"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardHistory"];
                };
            };
        };
    };
    card_inspect_placements: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectCardPlacements"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardPlacements"];
                };
            };
        };
    };
    card_inspect_tags: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectCardTags"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardTags"];
                };
            };
        };
    };
    card_list: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListCards"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardList"];
                };
            };
        };
    };
    card_move: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_MoveCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_read: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_resolve_deletion: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveCardDeletion"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_resolve_placement: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveCardPlacement"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_resolve_tag: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveCardTag"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_resolve_text: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveCardText"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_restore: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RestoreCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_restore_text: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RestoreCardText"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_search: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_SearchCards"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SearchResults"];
                };
            };
        };
    };
    card_set_completed: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_SetCardCompleted"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_set_tag: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_SetCardTag"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    card_trash: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_TrashCard"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CardSnapshot"];
                };
            };
        };
    };
    column_create: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CreateColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_inspect_positions: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectColumnPositions"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnPositions"];
                };
            };
        };
    };
    column_list: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListColumns"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnList"];
                };
            };
        };
    };
    column_move: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_MoveColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_read: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_rename: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RenameColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_resolve_deletion: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveColumnDeletion"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_resolve_name: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveColumnName"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_resolve_position: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveColumnPosition"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_restore: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RestoreColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    column_trash: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_TrashColumn"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ColumnSnapshot"];
                };
            };
        };
    };
    history_clear: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ClearHistory"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_HistoryPreview"];
                };
            };
        };
    };
    history_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectHistory"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_HistoryPreview"];
                };
            };
        };
    };
    installation_cleanup: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CleanupCommand"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_CleanupView"];
                };
            };
        };
    };
    installation_setup: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_SetupCommand"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SetupView"];
                };
            };
        };
    };
    invitation_cancel: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CancelInvitation"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_InvitationSnapshot"];
                };
            };
        };
    };
    invitation_create: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CreateInvitation"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_InvitationSnapshot"];
                };
            };
        };
    };
    invitation_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectInvitation"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_InvitationSnapshot"];
                };
            };
        };
    };
    invitation_list: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListInvitations"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_InvitationList"];
                };
            };
        };
    };
    maintenance_execute: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_MaintenanceCommand"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_MaintenanceView"];
                };
            };
        };
    };
    pairing_cancel: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CancelPairing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_PairingSnapshot"];
                };
            };
        };
    };
    pairing_confirm: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ConfirmPairing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_PairingSnapshot"];
                };
            };
        };
    };
    pairing_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectPairing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_PairingSnapshot"];
                };
            };
        };
    };
    pairing_list: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListPairings"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_PairingList"];
                };
            };
        };
    };
    pairing_reject: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RejectPairing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_PairingSnapshot"];
                };
            };
        };
    };
    pairing_unlink: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_UnlinkPairing"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_PairingSnapshot"];
                };
            };
        };
    };
    space_backups_delete: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_DeleteDailyBackup"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_DailyBackups"];
                };
            };
        };
    };
    space_backups_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectDailyBackups"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_DailyBackups"];
                };
            };
        };
    };
    space_backups_read: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadDailyBackup"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceArchive"];
                };
            };
        };
    };
    space_backups_retry: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RetryDailyBackup"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_DailyBackups"];
                };
            };
        };
    };
    create: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CreateSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    space_export: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ExportSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceArchive"];
                };
            };
        };
    };
    space_import: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ImportSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ImportedSpace"];
                };
            };
        };
    };
    list: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListSpaces"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceList"];
                };
            };
        };
    };
    read: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    space_recovery_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectRecovery"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_RecoveryState"];
                };
            };
        };
    };
    space_recovery_inspect_missing: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectMissingRecovery"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_MissingRecoveryState"];
                };
            };
        };
    };
    space_recovery_pause: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RecoveryPause"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_RecoveryState"];
                };
            };
        };
    };
    space_recovery_read_backup: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadSafetyBackup"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceArchive"];
                };
            };
        };
    };
    space_recovery_restore: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RestoreSnapshot"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_RestoredSnapshot"];
                };
            };
        };
    };
    space_recovery_restore_missing: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RestoreMissingSnapshot"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_ImportedSpace"];
                };
            };
        };
    };
    rename: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RenameSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    space_resolve_deletion: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveSpaceDeletion"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    space_resolve_name: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveSpaceName"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    restore: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RestoreSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    trash: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_TrashSpace"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SpaceSnapshot"];
                };
            };
        };
    };
    sync_catalog: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CatalogSync"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SyncCatalog"];
                };
            };
        };
    };
    sync_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectSync"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SyncControl"];
                };
            };
        };
    };
    sync_pause: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_PauseSync"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SyncControl"];
                };
            };
        };
    };
    sync_pull: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_PullSync"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SyncPage"];
                };
            };
        };
    };
    sync_push: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_PushSync"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SyncPage"];
                };
            };
        };
    };
    sync_select: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_SelectSync"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_SyncControl"];
                };
            };
        };
    };
    tag_create: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_CreateTag"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagSnapshot"];
                };
            };
        };
    };
    tag_delete: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_DeleteTag"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagSnapshot"];
                };
            };
        };
    };
    tag_list: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ListTags"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagList"];
                };
            };
        };
    };
    tag_read: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ReadTag"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagSnapshot"];
                };
            };
        };
    };
    tag_rename: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_RenameTag"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagSnapshot"];
                };
            };
        };
    };
    tag_resolve_deletion: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveTagDeletion"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagSnapshot"];
                };
            };
        };
    };
    tag_resolve_names: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolveTagNames"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TagList"];
                };
            };
        };
    };
    trash_inspect: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_InspectTrash"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TrashPreview"];
                };
            };
        };
    };
    trash_purge: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_PurgeTrash"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TrashPreview"];
                };
            };
        };
    };
    trash_resolve_purge: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_ResolvePurge"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_TrashPreview"];
                };
            };
        };
    };
    updates_execute: {
        parameters: {
            query?: never;
            header?: never;
            path?: never;
            cookie?: never;
        };
        requestBody: {
            content: {
                "application/json": components["schemas"]["CommandRequest_UpdateCommand"];
            };
        };
        responses: {
            200: {
                headers: {
                    [name: string]: unknown;
                };
                content: {
                    "application/json": components["schemas"]["CommandResponse_UpdateView"];
                };
            };
        };
    };
}
