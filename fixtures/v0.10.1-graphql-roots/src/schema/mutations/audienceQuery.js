const {mutationsMixin} = require('../../helpers/crudSchemaMixins');
const AudienceQueryType = require('../types/AudienceQueryType');

module.exports = {
  ...mutationsMixin({
    namespace: 'advertiser',
    type: AudienceQueryType,
    commonResolve: (parent, args, context) => context,
    extensions: {
      archive: {
        resolve() {
          return true;
        },
      },
      copy: {
        resolve() {
          return true;
        },
      },
    },
  }),
};
