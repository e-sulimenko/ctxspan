const {queryMixin} = require('../../helpers/crudSchemaMixins');
const {ActivityLogType} = require('../types/ActivityLogType');

const queries = queryMixin({
  type: ActivityLogType,
  extensions: {
    stamp: {
      resolve() {
        return 1;
      },
    },
  },
});

// The v0.9.4 alias form: the mixin result is destructured into a field.
module.exports = {
  activityLog: queries.activityLog,
};
