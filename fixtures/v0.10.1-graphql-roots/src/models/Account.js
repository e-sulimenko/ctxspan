const mongoose = require('mongoose');

const Account = mongoose.model('Account', new mongoose.Schema({
  id: {type: String},
  name: {type: String},
}));

module.exports = Account;
